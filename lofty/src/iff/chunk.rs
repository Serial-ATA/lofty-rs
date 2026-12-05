use crate::config::{ParseOptions, ParsingMode};
use crate::error::{FakeTagError, SizeMismatchError, TooMuchDataError};
use crate::id3::v2::error::Id3v2ParseError;
use crate::id3::v2::tag::Id3v2Tag;
use crate::iff::error::ChunkParseError;
use crate::macros::try_vec;
use crate::util::text::utf8_decode;

use std::io::{Read, Seek, SeekFrom, Take, Write};
use std::marker::PhantomData;

use byteorder::{ByteOrder, ReadBytesExt, WriteBytesExt};

const FOURCC_LEN: usize = 4;
/// IFF chunk with a 32-bit size (default)
pub(crate) const IFF_CHUNK_HEADER_SIZE: u32 = 8;
/// IFF chunk header with a 64-bit size
pub(crate) const IFF_CHUNK_HEADER_64_BIT_SIZE: u32 = 12;

/// Marker trait for IFF chunk size fields (`u32` or `u64`)
///
/// [`Chunks`] is used in both 32-bit and 64-bit chunked formats
pub(crate) trait ChunkSize: Copy {
	const CHUNK_HEADER_LEN: u64 = (FOURCC_LEN + size_of::<Self>()) as u64;

	fn read<R: Read, B: ByteOrder>(reader: &mut R) -> std::io::Result<u64>;
	fn try_from_u64(size: u64) -> Option<Self>;
	fn write<W: Write, B: ByteOrder>(self, writer: &mut W) -> std::io::Result<()>;
}

impl ChunkSize for u32 {
	fn read<R: Read, B: ByteOrder>(reader: &mut R) -> std::io::Result<u64> {
		reader.read_u32::<B>().map(u64::from)
	}

	fn try_from_u64(size: u64) -> Option<Self> {
		Self::try_from(size).ok()
	}

	fn write<W: Write, B: ByteOrder>(self, writer: &mut W) -> std::io::Result<()> {
		writer.write_u32::<B>(self)
	}
}

impl ChunkSize for u64 {
	fn read<R: Read, B: ByteOrder>(reader: &mut R) -> std::io::Result<u64> {
		reader.read_u64::<B>()
	}

	fn try_from_u64(size: u64) -> Option<Self> {
		Some(size)
	}

	fn write<W: Write, B: ByteOrder>(self, writer: &mut W) -> std::io::Result<()> {
		writer.write_u64::<B>(self)
	}
}

// <https://www-mmsp.ece.mcgill.ca/Documents/AudioFormats/AIFF/Docs/AIFF-1.3.pdf>:
//
// "the concatenation of four printable ASCII character in the range '
// ' (SP, 0x20) through '~' (0x7E). Spaces (0x20) cannot precede printing
// characters; trailing spaces are allowed. Control characters are forbidden."
#[allow(clippy::let_and_return)]
pub(crate) fn valid_fourcc(fourcc: [u8; 4]) -> bool {
	let mut has_spaces = false;
	fourcc.iter().all(|b| {
		if *b == 0x20 {
			has_spaces = true;
		}

		let valid_char = (0x20..=0x7E).contains(b) && (!has_spaces || *b == 0x20);
		valid_char
	})
}

/// A reader for 64-bit IFF chunks
pub(crate) type Chunks64<R, B> = Chunks<R, B, u64>;
/// A reader for 32-bit IFF chunks
pub(crate) type Chunks32<R, B> = Chunks<R, B, u32>;

/// An IFF chunk reader
///
/// See [`Chunks32`] and [`Chunks64`]
pub(crate) struct Chunks<R, B, Size = u32> {
	total_size: u64,
	remaining_size: u64,
	current_chunk_size: u64,
	current_chunk_remaining_size: u64,
	reader: R,
	_phantom: PhantomData<(B, Size)>,
}

impl<R, B, Size> Chunks<R, B, Size>
where
	R: Read + Seek,
	B: ByteOrder,
	Size: ChunkSize,
{
	#[must_use]
	pub const fn new(reader: R, file_size: u64) -> Self {
		Self {
			total_size: file_size,
			remaining_size: file_size,
			current_chunk_size: 0,
			current_chunk_remaining_size: 0,
			reader,
			_phantom: PhantomData,
		}
	}

	pub fn stream_position(&self) -> u64 {
		self.total_size - self.remaining_size
	}

	pub fn into_inner(self) -> R {
		self.reader
	}

	/// Get the next chunk in the stream, if it exists
	///
	/// This will return `Ok(None)` on EOF.
	pub fn next(
		&mut self,
		parse_mode: ParsingMode,
	) -> Result<Option<Chunk<'_, R, B, Size>>, ChunkParseError> {
		self.skip()?;

		if self.remaining_size < Size::CHUNK_HEADER_LEN {
			return Ok(None);
		}

		let start_pos = self.total_size - self.remaining_size;

		let mut fourcc = [0; 4];
		self.reader.read_exact(&mut fourcc)?;

		// Maybe we're eating into some junk? just assume the rest of the stream is useless
		if !valid_fourcc(fourcc) {
			log::warn!("Encountered invalid FourCC, stopping");

			self.remaining_size = 0;

			if parse_mode == ParsingMode::Strict {
				return Err(SizeMismatchError.into());
			}

			return Ok(None);
		}

		let size = Size::read::<_, B>(&mut self.reader)?;

		log::trace!(
			"Parsed chunk header: (FourCC={}, size={size})",
			fourcc.escape_ascii()
		);

		self.remaining_size -= Size::CHUNK_HEADER_LEN;
		if size > self.remaining_size {
			log::warn!(
				"Chunk exceeds reader size, stopping (size: {size}, remaining: {})",
				self.remaining_size
			);

			self.remaining_size = 0;

			if parse_mode == ParsingMode::Strict {
				return Err(SizeMismatchError.into());
			}

			return Ok(None);
		}

		self.current_chunk_size = size;
		self.current_chunk_remaining_size = size;

		Ok(Some(Chunk {
			file_remaining_size: &mut self.remaining_size,
			chunk_remaining_size: &mut self.current_chunk_remaining_size,
			start_pos,
			fourcc,
			size,
			reader: self.reader.by_ref().take(size),
			_phantom: PhantomData,
		}))
	}

	/// Skip the rest of the current chunk's content
	pub fn skip(&mut self) -> Result<(), ChunkParseError> {
		if self.current_chunk_remaining_size > 0 {
			log::trace!(
				"skipping {} bytes in the current chunk",
				self.current_chunk_remaining_size
			);

			let Ok(offset) = i64::try_from(self.current_chunk_remaining_size) else {
				return Err(TooMuchDataError.into());
			};

			self.reader.seek(SeekFrom::Current(offset))?;

			self.remaining_size = self
				.remaining_size
				.saturating_sub(self.current_chunk_remaining_size);

			self.current_chunk_remaining_size = 0;
		}

		self.correct_position(self.current_chunk_size)?;
		self.current_chunk_size = 0;

		Ok(())
	}

	fn correct_position(&mut self, current_chunk_size: u64) -> Result<(), ChunkParseError> {
		// Chunks are expected to start on even boundaries, and are padded
		// with a 0 if necessary. This is NOT the null terminator of the value,
		// and it is NOT included in the chunk's size

		let mut padding_size = 1;
		if current_chunk_size.is_multiple_of(2) || self.remaining_size < padding_size {
			return Ok(());
		}

		let padding_byte = self.reader.read_u8()?;

		// Unfortunately, not all encoders get padding bytes correct and include them in the chunk
		// size, so we need to check if we're eating into another chunk.
		if padding_byte != 0 && self.remaining_size > 4 {
			let mut next_fourcc = [padding_byte, 0, 0, 0];
			self.reader.read_exact(&mut next_fourcc[1..])?;

			let seek_back;
			if valid_fourcc(next_fourcc) {
				// Eating into the next chunk, so assume the padding was already consumed
				seek_back = -4;
				padding_size = 0;
			} else {
				// Maybe the encoder wrote a junk padding byte? or the next chunk fourcc is junk?
				// who knows. will probably error later.
				seek_back = -3;
			}

			self.reader.seek(SeekFrom::Current(seek_back))?;
		}

		self.remaining_size = self.remaining_size.saturating_sub(padding_size);

		Ok(())
	}
}

pub(crate) struct Chunk<'a, R, B, Size = u32> {
	file_remaining_size: &'a mut u64,
	chunk_remaining_size: &'a mut u64,
	start_pos: u64,
	pub fourcc: [u8; 4],
	size: u64,
	reader: Take<&'a mut R>,
	_phantom: PhantomData<(B, Size)>,
}

impl<R: Read + Seek, B, Size> Chunk<'_, R, B, Size> {
	/// Get the size of the chunk
	///
	/// This does **not** include the size of the chunk header.
	pub fn size(&self) -> u64 {
		self.size
	}

	/// Get the number of unread bytes remaining in the chunk
	pub fn remaining_size(&self) -> u64 {
		*self.chunk_remaining_size
	}

	/// Get the start position of the chunk in the stream
	pub fn start(&self) -> u64 {
		self.start_pos
	}

	/// Read a UTF-8 string from the chunk
	///
	/// If `size` isn't provided, the string is assumed to take up the entire chunk's content.
	pub fn read_string(&mut self, size: Option<u64>) -> Result<String, ChunkParseError> {
		let content = self.read_size(size.unwrap_or(self.size()))?;
		utf8_decode(content).map_err(|e| ChunkParseError::from(e).with_fourcc(self.fourcc))
	}

	/// Read the entire chunk's content
	pub fn content(&mut self) -> Result<Vec<u8>, ChunkParseError> {
		self.read_size(self.size())
	}

	fn read_size(&mut self, size: u64) -> Result<Vec<u8>, ChunkParseError> {
		let Ok(size) = usize::try_from(size) else {
			return Err(ChunkParseError::from(TooMuchDataError).with_fourcc(self.fourcc));
		};

		let mut content =
			try_vec![0; size].map_err(|e| ChunkParseError::from(e).with_fourcc(self.fourcc))?;
		self.read_exact(&mut content)
			.map_err(|e| ChunkParseError::from(e).with_fourcc(self.fourcc))?;
		Ok(content)
	}

	/// Parse this chunk as an ID3v2 tag
	pub fn id3_chunk(
		&mut self,
		parse_options: ParseOptions,
	) -> Result<Option<Id3v2Tag>, Id3v2ParseError> {
		use crate::id3::v2::header::Id3v2Header;
		use crate::id3::v2::read::parse_id3v2;

		let content = self.content()?;

		if content.len() < 10 {
			log::warn!("ID3 chunk too small to contain a valid header");
			if parse_options.parsing_mode == ParsingMode::Strict {
				return Err(FakeTagError.into());
			}
			return Ok(None);
		}

		let reader = &mut &*content;

		let header = Id3v2Header::parse(reader, parse_options)?;
		let id3v2 = parse_id3v2(reader, header, parse_options)?;

		Ok(Some(id3v2))
	}
}

impl<R: Read + Seek, B: ByteOrder, Size: ChunkSize> Chunk<'_, R, B, Size> {
	/// Get a reader for the chunks contained within this chunk
	pub fn sub_chunks(&mut self) -> Chunks<&mut Self, B, Size> {
		Chunks::new(self, *self.chunk_remaining_size)
	}
}

impl<R: Read, B, Size> Read for Chunk<'_, R, B, Size> {
	fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
		let bytes_read = self.reader.read(buf)?;
		*self.file_remaining_size = self.file_remaining_size.saturating_sub(bytes_read as u64);
		*self.chunk_remaining_size = self.chunk_remaining_size.saturating_sub(bytes_read as u64);
		Ok(bytes_read)
	}
}

impl<R: Seek, B, Size> Seek for Chunk<'_, R, B, Size> {
	fn seek(&mut self, pos: SeekFrom) -> std::io::Result<u64> {
		let old_limit = self.reader.limit();
		let ret = self.reader.seek(pos)?;
		let new_limit = self.reader.limit();

		if new_limit > old_limit {
			let diff = new_limit - old_limit;
			*self.file_remaining_size = self.file_remaining_size.saturating_add(diff);
			*self.chunk_remaining_size = self.chunk_remaining_size.saturating_add(diff);
		} else {
			let diff = old_limit - new_limit;
			*self.file_remaining_size = self.file_remaining_size.saturating_sub(diff);
			*self.chunk_remaining_size = self.chunk_remaining_size.saturating_sub(diff);
		}

		Ok(ret)
	}
}
