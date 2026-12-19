use super::constants::{GENRES, ID3V1_TAG_MARKER};
use super::tag::Id3v1Tag;
use crate::config::ParsingMode;
use crate::error::FakeTagError;
use crate::id3::v1::error::Id3v1ParseError;
use crate::util::text::{ascii_number, latin1_decode};

impl Id3v1Tag {
	/// This is **NOT** a public API
	#[doc(hidden)]
	pub fn parse(reader: [u8; 128], parse_mode: ParsingMode) -> Result<Self, Id3v1ParseError> {
		let mut tag = Self {
			title: None,
			artist: None,
			album: None,
			year: None,
			comment: None,
			track_number: None,
			genre: None,
		};

		if reader[..3] != ID3V1_TAG_MARKER {
			return Err(FakeTagError.into());
		}

		let reader = &reader[3..];

		tag.title = decode_text(&reader[..30]);
		tag.artist = decode_text(&reader[30..60]);
		tag.album = decode_text(&reader[60..90]);

		tag.year = try_parse_year(&reader[90..94], parse_mode)?;

		// Determine the range of the comment (30 bytes for ID3v1 and 28 for ID3v1.1)
		// We check for the null terminator 28 bytes in, and for a non-zero track number after it.
		// A track number of 0 is invalid.
		let range = if reader[122] == 0 && reader[123] != 0 {
			tag.track_number = Some(reader[123]);

			94_usize..123
		} else {
			94..124
		};

		tag.comment = decode_text(&reader[range]);

		if reader[124] < GENRES.len() as u8 {
			tag.genre = Some(reader[124]);
		}

		Ok(tag)
	}
}

fn decode_text(data: &[u8]) -> Option<String> {
	let mut first_null_pos = data.len();
	if let Some(null_pos) = data.iter().position(|&b| b == 0) {
		if null_pos == 0 {
			return None;
		}

		if data[null_pos..].iter().any(|b| *b != b'\0') {
			log::warn!("ID3v1 text field contains trailing junk, skipping");
		}

		first_null_pos = null_pos;
	}

	Some(latin1_decode(&data[..first_null_pos]))
}

fn try_parse_year(input: &[u8], parse_mode: ParsingMode) -> Result<Option<u16>, Id3v1ParseError> {
	// lofty writes "\0\0\0\0" for an empty year rather than "0000", so an entirely zeroed field is
	// treated as "no year" in every parsing mode, keeping it distinct from a literal "0000". Without
	// that, a tag we have just written could not be read back in strict mode. This deviates from the
	// official ID3v1 suite, which expects a NULL year to be a decoding failure.
	// See https://github.com/Serial-ATA/lofty-rs/issues/837
	if input.iter().all(|&byte| byte == 0) {
		return Ok(None);
	}

	let (num_digits, year) = ascii_number(input);
	if num_digits != 4 {
		// The official test suite says that any year that isn't 4 characters should be a decoding failure.
		if parse_mode == ParsingMode::Strict {
			return Err(Id3v1ParseError::non_digit_year());
		}

		return Ok(None);
	}

	Ok(Some(year as u16))
}
