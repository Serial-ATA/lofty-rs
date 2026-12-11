use crate::config::ParsingMode;
use crate::error::{NotEnoughDataError, SizeMismatchError};
use crate::macros::try_vec;
use crate::mp4::error::AtomParseError;
use crate::util::text::utf8_decode;

use std::borrow::Cow;
use std::io::{Read, Seek, SeekFrom};

use byteorder::{BigEndian, ReadBytesExt};

pub(super) const FOURCC_LEN: u64 = 4;
pub(super) const IDENTIFIER_LEN: u64 = 4;

/// The size of a 32-bit atom header
///
/// Size (4)
/// Identifier (4)
pub(super) const ATOM_HEADER_LEN: u64 = size_of::<u32>() as u64 + IDENTIFIER_LEN;
/// The size of an extended (64-bit) atom header
pub(super) const EXTENDED_ATOM_HEADER_LEN: u64 = ATOM_HEADER_LEN + size_of::<u64>() as u64;

/// Represents an `MP4` atom identifier
#[derive(Eq, PartialEq, Debug, Clone)]
pub enum AtomIdent<'a> {
	/// A four byte identifier
	///
	/// Many FOURCCs start with `0xA9` (©), and should be human-readable.
	Fourcc([u8; 4]),
	/// A freeform identifier
	///
	/// # Example
	///
	/// ```text
	/// ----:com.apple.iTunes:SUBTITLE
	/// ─┬── ────────┬─────── ───┬────
	///  ╰freeform identifier    ╰name
	///              |
	///              ╰mean
	/// ```
	Freeform {
		/// A string using a reverse DNS naming convention
		mean: Cow<'a, str>,
		/// A string identifying the atom
		name: Cow<'a, str>,
	},
}

impl<'a> AtomIdent<'a> {
	/// Obtains a borrowed instance
	pub fn as_borrowed(&'a self) -> Self {
		match self {
			Self::Fourcc(fourcc) => Self::Fourcc(*fourcc),
			Self::Freeform { mean, name } => Self::Freeform {
				mean: Cow::Borrowed(mean),
				name: Cow::Borrowed(name),
			},
		}
	}

	/// Obtains an owned instance
	pub fn into_owned(self) -> AtomIdent<'static> {
		match self {
			Self::Fourcc(fourcc) => AtomIdent::Fourcc(fourcc),
			Self::Freeform { mean, name } => AtomIdent::Freeform {
				mean: Cow::Owned(mean.into_owned()),
				name: Cow::Owned(name.into_owned()),
			},
		}
	}
}

impl core::fmt::Display for AtomIdent<'_> {
	fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
		match self {
			AtomIdent::Fourcc(fourcc) => write!(f, "{}", fourcc.escape_ascii()),
			AtomIdent::Freeform { mean, name } => write!(f, "----:{mean}:{name}"),
		}
	}
}

#[derive(Debug)]
pub(crate) struct AtomInfo {
	/// The start position of the atom's header
	pub(crate) start: u64,
	/// The length of the atom, including its header
	pub(crate) len: u64,
	/// Whether the atom is extended (has a 64-bit size)
	pub(crate) extended: bool,
	pub(crate) ident: AtomIdent<'static>,
}

// The spec permits any characters to be used in atom identifiers. This doesn't
// leave us any room for error detection.
//
// TagLib has decided on a character set to consider valid, so we will do the same:
// <https://github.com/taglib/taglib/issues/1077#issuecomment-1440385838>
fn is_valid_identifier_byte(b: u8) -> bool {
	(b' '..=b'~').contains(&b) || b == b'\xA9'
}

impl AtomInfo {
	pub(crate) fn read<R>(
		reader: &mut R,
		reader_size: u64,
		parse_mode: ParsingMode,
	) -> Result<Option<Self>, AtomParseError>
	where
		R: Read + Seek,
	{
		Self::read_inner(reader, reader_size, parse_mode, false)
	}

	fn read_inner<R>(
		reader: &mut R,
		mut reader_size: u64,
		parse_mode: ParsingMode,
		in_freeform: bool,
	) -> Result<Option<Self>, AtomParseError>
	where
		R: Read + Seek,
	{
		let start = reader.stream_position()?;

		let len_raw = u64::from(reader.read_u32::<BigEndian>()?);

		let mut identifier = [0; IDENTIFIER_LEN as usize];
		reader.read_exact(&mut identifier)?;

		if !identifier.iter().copied().all(is_valid_identifier_byte) {
			// The atom identifier contains invalid characters
			//
			// Seek to the end, since we can't recover from this
			reader.seek(SeekFrom::End(0))?;

			match parse_mode {
				ParsingMode::Strict => {
					return Err(AtomParseError::message(
						None,
						format!(
							"atom ident '{}' contains invalid characters",
							identifier.escape_ascii()
						),
					));
				},
				ParsingMode::BestAttempt | ParsingMode::Relaxed => {
					log::warn!("Encountered an atom with invalid characters, stopping");
					return Ok(None);
				},
			}
		}

		let (len, extended, header_len) = match len_raw {
			// The atom extends to the end of the file
			0 => {
				let pos = reader.stream_position()?;
				let end = reader.seek(SeekFrom::End(0))?;

				reader.seek(SeekFrom::Start(pos))?;

				(end - pos, false, ATOM_HEADER_LEN)
			},
			// There's an extended length
			1 => (
				reader.read_u64::<BigEndian>()?,
				true,
				EXTENDED_ATOM_HEADER_LEN,
			),
			_ => (len_raw, false, ATOM_HEADER_LEN),
		};

		if len < header_len {
			// Seek to the end, since we can't recover from this
			reader.seek(SeekFrom::End(0))?;

			return Err(NotEnoughDataError::new(Some(8)).into());
		}

		// `len` includes itself and the identifier
		if (len - header_len) > reader_size {
			log::warn!(
				"Atom size exceeds remaining data (ident={} len={}, remaining={})",
				identifier.escape_ascii(),
				len,
				reader_size
			);

			// As with all formats, there's a good chance certain software won't know how to actually use padding.
			// If the file ends with an incorrectly sized padding atom, we can just ignore it.
			let skippable = (parse_mode != ParsingMode::Strict && identifier == *b"free")
				|| parse_mode == ParsingMode::Relaxed;
			if skippable {
				// Seek to the end, as we cannot gather anything else from the file
				reader.seek(SeekFrom::End(0))?;
				return Ok(None);
			}

			return Err(SizeMismatchError.into());
		}

		let atom_ident;
		if identifier == *b"----" && !in_freeform {
			reader_size -= header_len;
			if reader_size < ATOM_HEADER_LEN {
				return Err(NotEnoughDataError::new(Some(ATOM_HEADER_LEN as usize)).into());
			}

			atom_ident = parse_freeform(reader, len - header_len, parse_mode)?;
		} else {
			atom_ident = AtomIdent::Fourcc(identifier);
		}

		Ok(Some(Self {
			start,
			len,
			extended,
			ident: atom_ident,
		}))
	}

	/// The size of the atom's header
	///
	/// This is the atom's length + identifier + extended size (if applicable)
	pub(crate) fn header_size(&self) -> u64 {
		if !self.extended {
			return ATOM_HEADER_LEN;
		}

		EXTENDED_ATOM_HEADER_LEN
	}

	/// The start position of the atom's data
	pub(crate) fn data_start(&self) -> u64 {
		self.start + self.header_size()
	}

	/// The size of the atom's data
	pub(crate) fn data_len(&self) -> u64 {
		self.len - self.header_size()
	}
}

fn parse_freeform<R>(
	data: &mut R,
	atom_len: u64,
	parse_mode: ParsingMode,
) -> Result<AtomIdent<'static>, AtomParseError>
where
	R: Read + Seek,
{
	// ---- header + mean header + name header = 24
	const MINIMUM_FREEFORM_LEN: u64 = ATOM_HEADER_LEN * 3;

	if atom_len < MINIMUM_FREEFORM_LEN {
		return Err(NotEnoughDataError::new(Some(MINIMUM_FREEFORM_LEN as usize)).into());
	}

	let mut atom_len = atom_len;
	let mean = freeform_chunk(data, b"mean", &mut atom_len, parse_mode)?;
	let name = freeform_chunk(data, b"name", &mut atom_len, parse_mode)?;

	Ok(AtomIdent::Freeform {
		mean: mean.into(),
		name: name.into(),
	})
}

fn freeform_chunk<R>(
	data: &mut R,
	name: &[u8],
	reader_size: &mut u64,
	parse_mode: ParsingMode,
) -> Result<String, AtomParseError>
where
	R: Read + Seek,
{
	let Some(AtomInfo {
		ident: AtomIdent::Fourcc(fourcc),
		len,
		..
	}) = AtomInfo::read_inner(data, *reader_size, parse_mode, true)?
	else {
		return Err(AtomParseError::message(
			None,
			"found freeform identifier \"----\" with no trailing \"mean\" or \"name\" atoms",
		));
	};

	if fourcc != name {
		return Err(AtomParseError::message(
			None,
			format!(
				"expected \"{}\" chunk, found \"{}\"",
				name.escape_ascii(),
				fourcc.escape_ascii()
			),
		));
	}

	if len < 12 {
		return Err(NotEnoughDataError::new(Some(12)).into());
	}

	if len > *reader_size {
		return Err(SizeMismatchError.into());
	}

	// Version (1)
	// Flags (3)
	data.seek(SeekFrom::Current(4))?;

	// Already read the size (4) + identifier (4) + version/flags (4)
	let mut content = try_vec![0; (len - 12) as usize]?;
	data.read_exact(&mut content)?;

	*reader_size -= len;

	utf8_decode(content).map_err(Into::into)
}

#[cfg(test)]
mod tests {
	use super::*;

	// Verify that we could create freeform AtomIdent constants
	#[allow(dead_code)]
	const FREEFORM_ATOM_IDENT: AtomIdent<'_> = AtomIdent::Freeform {
		mean: Cow::Borrowed("mean"),
		name: Cow::Borrowed("name"),
	};

	#[test]
	fn extended_freeform_too_small_is_size_mismatch() {
		use std::error::Error as _;
		use std::io::Cursor;

		fn child(ident: [u8; 4], payload: &[u8]) -> Vec<u8> {
			let mut body = vec![0u8; 4];
			body.extend_from_slice(payload);
			let mut v = ((8 + body.len()) as u32).to_be_bytes().to_vec();
			v.extend_from_slice(&ident);
			v.extend_from_slice(&body);
			v
		}

		let mean = child(*b"mean", b"com.apple.iTunes");
		let name = child(*b"name", b"SYNTHETIC_KEY___");

		// Declared largesize is 8 bytes short of the actual header + children
		let largesize = 16 + (mean.len() + name.len()) as u64 - 8;
		let mut bytes = 1u32.to_be_bytes().to_vec();
		bytes.extend_from_slice(b"----");
		bytes.extend_from_slice(&largesize.to_be_bytes());
		bytes.extend_from_slice(&mean);
		bytes.extend_from_slice(&name);

		let total = bytes.len() as u64;
		let mut cursor = Cursor::new(bytes);
		let result = AtomInfo::read(&mut cursor, total, ParsingMode::BestAttempt);

		let err = match result {
			Err(err) => err,
			Ok(info) => panic!("expected size-mismatch error, got atom: {info:?}"),
		};

		let mut chain = err.to_string();
		let mut source = err.source();
		while let Some(source_err) = source {
			chain.push_str(&source_err.to_string());
			source = source_err.source();
		}
		assert!(
			chain.contains("invalid item size"),
			"expected a size-mismatch error, got: {chain}"
		);
	}
}
