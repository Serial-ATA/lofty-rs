use crate::config::ParsingMode;
use crate::error::{SizeMismatchError, TooMuchDataError};
use crate::mp4::atom_info::{ATOM_HEADER_LEN, AtomIdent, AtomInfo};
use crate::mp4::error::AtomParseError;
use crate::util::io::{ReadSeek, SeekStreamLen};

use std::io::{Read, Seek, SeekFrom};

use byteorder::{BigEndian, ReadBytesExt};

/// A reader for an MP4 file
///
/// This is a special wrapper around a reader that provides:
///
/// * [`Self::next`] to read atoms.
/// * `read_u*` methods to read integers without needing to specify the endianness.
/// * Bounds checking on reads and seeks to prevent going outside the file.
pub(crate) struct AtomReader<R> {
	reader: R,
	start: u64,
	remaining_size: u64,
	current_atom_remaining_size: u64,
	len: u64,
	parse_mode: ParsingMode,
}

impl<R> AtomReader<R>
where
	R: Read + Seek,
{
	/// Create a new `AtomReader`
	pub fn new(mut reader: R, parse_mode: ParsingMode) -> std::io::Result<Self> {
		let len = reader.stream_len_hack()?;
		Ok(Self {
			reader,
			start: 0,
			remaining_size: len,
			current_atom_remaining_size: 0,
			len,
			parse_mode,
		})
	}

	/// Get the total length of the reader, including bytes already read
	pub fn len(&self) -> u64 {
		self.len
	}

	/// Get the number of unread bytes remaining within this reader's bounds
	pub fn remaining_size(&self) -> u64 {
		self.remaining_size
	}

	fn skip(&mut self) -> Result<(), AtomParseError> {
		if self.current_atom_remaining_size > 0 {
			log::trace!(
				"attempting to skip {} bytes in the current atom",
				self.current_atom_remaining_size
			);

			let Ok(offset) = i64::try_from(self.current_atom_remaining_size) else {
				return Err(TooMuchDataError.into());
			};

			self.reader.seek(SeekFrom::Current(offset))?;

			self.remaining_size = self
				.remaining_size
				.saturating_sub(self.current_atom_remaining_size);

			self.current_atom_remaining_size = 0;
		}

		Ok(())
	}

	/// Read the next atom in the file
	///
	/// This will leave the reader at the beginning of the atom content.
	pub fn next(&mut self) -> Result<Option<AtomHandle<'_, R>>, AtomParseError> {
		self.skip()?;

		if self.remaining_size == 0 {
			return Ok(None);
		}

		if self.remaining_size < ATOM_HEADER_LEN {
			return Err(SizeMismatchError.into());
		}

		let info = AtomInfo::read(self, self.remaining_size, self.parse_mode)?;
		let Some(info) = info else {
			return Ok(None);
		};

		let current_pos = self.stream_position()?;
		let atom_end = info.start + info.len;
		self.current_atom_remaining_size = atom_end.saturating_sub(current_pos);

		Ok(Some(AtomHandle { reader: self, info }))
	}

	/// Find the next atom with the given fourcc, skipping any other atoms
	pub fn find(&mut self, expected: [u8; 4]) -> Result<Option<AtomHandle<'_, R>>, AtomParseError> {
		let expected = AtomIdent::Fourcc(expected);

		loop {
			self.skip()?;

			if self.remaining_size == 0 {
				return Ok(None);
			}

			if self.remaining_size < ATOM_HEADER_LEN {
				return Err(SizeMismatchError.into());
			}

			let Some(info) = AtomInfo::read(self, self.remaining_size, self.parse_mode)? else {
				return Ok(None);
			};

			let current_pos = self.stream_position()?;
			let atom_end = info.start + info.len;
			self.current_atom_remaining_size = atom_end.saturating_sub(current_pos);

			if info.ident == expected {
				return Ok(Some(AtomHandle { reader: self, info }));
			}
		}
	}

	pub fn into_inner(self) -> R {
		self.reader
	}
}

impl<R> Read for AtomReader<R>
where
	R: Read,
{
	fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
		if self.remaining_size == 0 {
			return Ok(0);
		}

		let max_len = (buf.len() as u64).min(self.remaining_size) as usize;
		let r = self.reader.read(&mut buf[..max_len])?;
		self.remaining_size = self.remaining_size.saturating_sub(r as u64);
		self.current_atom_remaining_size =
			self.current_atom_remaining_size.saturating_sub(r as u64);

		Ok(r)
	}
}

impl<R> Seek for AtomReader<R>
where
	R: Read + Seek,
{
	fn seek(&mut self, pos: SeekFrom) -> std::io::Result<u64> {
		let bound_end = self.start + self.len;
		match pos {
			SeekFrom::Start(s) => {
				let target = s.clamp(self.start, bound_end);
				let ret = self.reader.seek(SeekFrom::Start(target))?;
				self.remaining_size = bound_end.saturating_sub(ret);
				self.current_atom_remaining_size = 0;
				Ok(ret)
			},
			SeekFrom::End(s) => {
				let target = if s >= 0 {
					bound_end
				} else {
					bound_end.saturating_sub(s.unsigned_abs()).max(self.start)
				};
				let ret = self.reader.seek(SeekFrom::Start(target))?;
				self.remaining_size = bound_end.saturating_sub(ret);
				self.current_atom_remaining_size = 0;
				Ok(ret)
			},
			SeekFrom::Current(s) => {
				let ret = self.reader.seek(SeekFrom::Current(s))?;
				if s < 0 {
					let abs = s.unsigned_abs();
					self.remaining_size = self.remaining_size.saturating_add(abs);
					self.current_atom_remaining_size =
						self.current_atom_remaining_size.saturating_add(abs);
				} else {
					let abs = s as u64;
					self.remaining_size = self.remaining_size.saturating_sub(abs);
					self.current_atom_remaining_size =
						self.current_atom_remaining_size.saturating_sub(abs);
				}
				Ok(ret)
			},
		}
	}
}

pub struct AtomHandle<'a, R> {
	reader: &'a mut AtomReader<R>,
	info: AtomInfo,
}

impl<R> AtomHandle<'_, R>
where
	R: Read,
{
	/// Get the parsed [`AtomInfo`]
	pub fn info(&self) -> &AtomInfo {
		&self.info
	}

	/// Consume the reader and return its [`AtomInfo`]
	pub fn into_info(self) -> AtomInfo {
		self.info
	}

	pub fn read_u8(&mut self) -> std::io::Result<u8> {
		ReadBytesExt::read_u8(self)
	}

	pub fn read_u16(&mut self) -> std::io::Result<u16> {
		ReadBytesExt::read_u16::<BigEndian>(self)
	}

	pub fn read_u24(&mut self) -> std::io::Result<u32> {
		ReadBytesExt::read_u24::<BigEndian>(self)
	}

	pub fn read_u32(&mut self) -> std::io::Result<u32> {
		ReadBytesExt::read_u32::<BigEndian>(self)
	}

	pub fn read_u64(&mut self) -> std::io::Result<u64> {
		ReadBytesExt::read_u64::<BigEndian>(self)
	}

	pub fn read_uint(&mut self, size: usize) -> std::io::Result<u64> {
		ReadBytesExt::read_uint::<BigEndian>(self, size)
	}

	/// Get a reader over this atom's children
	pub fn children(&mut self) -> AtomReader<&mut AtomReader<R>> {
		let remaining_size = self.reader.current_atom_remaining_size;
		let parse_mode = self.reader.parse_mode;
		AtomReader {
			reader: self.reader,
			start: self.info.start,
			remaining_size,
			current_atom_remaining_size: 0,
			len: self.info.len,
			parse_mode,
		}
	}

	/// Get a type-erased reader over this atom's children, for recursive traversal
	pub(crate) fn children_erased(&mut self) -> AtomReader<&mut (dyn ReadSeek + '_)>
	where
		R: Seek,
	{
		let remaining_size = self.reader.current_atom_remaining_size;
		let parse_mode = self.reader.parse_mode;
		AtomReader {
			reader: self.reader,
			start: self.info.start,
			remaining_size,
			current_atom_remaining_size: 0,
			len: self.info.len,
			parse_mode,
		}
	}

	/// Find the first child atom with the given fourcc, returning its [`AtomInfo`]
	pub fn find_child(&mut self, expected: [u8; 4]) -> Result<Option<AtomInfo>, AtomParseError>
	where
		R: Seek,
	{
		Ok(self.children().find(expected)?.map(AtomHandle::into_info))
	}

	/// Collect the [`AtomInfo`] of all direct children of this atom
	pub fn children_info(&mut self) -> Result<Vec<AtomInfo>, AtomParseError>
	where
		R: Seek,
	{
		let mut children = Vec::new();
		let mut reader = self.children();
		while let Some(atom) = reader.next()? {
			children.push(atom.into_info());
		}

		Ok(children)
	}
}

impl<R> Seek for AtomHandle<'_, R>
where
	R: Read + Seek,
{
	fn seek(&mut self, pos: SeekFrom) -> std::io::Result<u64> {
		let bound_end = self.info.start + self.info.len;
		match pos {
			SeekFrom::Start(s) => {
				let target = self.info.start.saturating_add(s).min(bound_end);
				let ret = self.reader.seek(SeekFrom::Start(target))?;
				self.reader.current_atom_remaining_size = bound_end.saturating_sub(ret);
				Ok(ret)
			},
			SeekFrom::End(s) => {
				let target = if s >= 0 {
					bound_end
				} else {
					bound_end
						.saturating_sub(s.unsigned_abs())
						.max(self.info.start)
				};
				let ret = self.reader.seek(SeekFrom::Start(target))?;
				self.reader.current_atom_remaining_size = bound_end.saturating_sub(ret);
				Ok(ret)
			},
			SeekFrom::Current(_) => self.reader.seek(pos),
		}
	}
}

impl<R> Read for AtomHandle<'_, R>
where
	R: Read,
{
	fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
		if self.reader.current_atom_remaining_size == 0 {
			return Ok(0);
		}

		let max_len = (buf.len() as u64).min(self.reader.current_atom_remaining_size) as usize;
		self.reader.read(&mut buf[..max_len])
	}
}
