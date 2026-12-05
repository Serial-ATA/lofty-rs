use super::FrameConstraints;
use crate::config::{ParsingMode, WriteOptions};
use crate::id3::v2::error::FrameParseError;
use crate::id3::v2::frame::content::verify_encoding;
use crate::id3::v2::frame::error::FrameEncodingError;
use crate::id3::v2::header::Id3v2Version;
use crate::id3::v2::{FrameFlags, FrameHeader, FrameId};
use crate::tag::items::Lang;
use crate::util::text::{
	DecodeTextResult, TextDecodeOptions, TextEncoding, decode_text,
	utf16_decode_terminated_maybe_bom,
};

use std::borrow::Cow;
use std::hash::{Hash, Hasher};
use std::io::Read;

use byteorder::ReadBytesExt;

// Generic struct for a text frame that has a language
//
// This exists to deduplicate some code between `CommentFrame` and `UnsynchronizedTextFrame`
struct LanguageFrame {
	pub encoding: TextEncoding,
	pub language: Lang,
	pub description: String,
	pub content: String,
}

impl FrameConstraints for LanguageFrame {
	const MIN_CONTENT_SIZE_V2: u32 = <Self as FrameConstraints>::MIN_CONTENT_SIZE_V4;
	const MIN_CONTENT_SIZE_V3: u32 = <Self as FrameConstraints>::MIN_CONTENT_SIZE_V4;

	// Text encoding (1)
	// Language (3)
	// Description (1)
	const MIN_CONTENT_SIZE_V4: u32 = 5;
}

impl LanguageFrame {
	fn parse<R>(
		reader: &mut R,
		parse_mode: ParsingMode,
		version: Id3v2Version,
	) -> Result<Option<Self>, FrameParseError>
	where
		R: Read,
	{
		let Ok(encoding_byte) = reader.read_u8() else {
			return Ok(None);
		};

		let encoding = verify_encoding(encoding_byte, version)?;

		let mut language = [0; 3];
		reader.read_exact(&mut language)?;

		let DecodeTextResult {
			content: description,
			bom,
			..
		} = decode_text(
			reader,
			TextDecodeOptions::new(parse_mode)
				.encoding(encoding)
				.terminated(true),
		)?;

		// There are 3 possibilities for UTF-16 encoded frames:
		//
		// * The description is the only string with a BOM
		// * The description is empty (has no BOM)
		// * All strings have a BOM
		//
		// To be safe, we change the encoding to the concrete variant determined from the description.
		// Otherwise, we just have to hope that the other fields are encoded properly.
		let endianness: Option<fn([u8; 2]) -> u16> = if encoding == TextEncoding::UTF16 {
			match bom {
				[0xFF, 0xFE] => Some(u16::from_le_bytes),
				[0xFE, 0xFF] => Some(u16::from_be_bytes),
				_ => None,
			}
		} else {
			None
		};

		let content;
		if let Some(endianness) = endianness {
			(content, _) = utf16_decode_terminated_maybe_bom(reader, endianness)?;
		} else {
			content = decode_text(
				reader,
				TextDecodeOptions::new(parse_mode).encoding(encoding),
			)?
			.content;
		}

		Ok(Some(Self {
			encoding,
			language,
			description,
			content,
		}))
	}

	fn create_bytes(
		mut encoding: TextEncoding,
		language: [u8; 3],
		description: &str,
		content: &str,
		write_options: WriteOptions,
	) -> Result<Vec<u8>, FrameEncodingError> {
		if write_options.use_id3v23 {
			encoding = encoding.to_id3v23();
		}

		if language.iter().any(|c| !c.is_ascii_alphabetic()) {
			return Err(FrameEncodingError::invalid_language(language));
		}

		let mut bytes = vec![encoding as u8];

		bytes.extend(language);
		bytes.extend(
			encoding
				.encode(description, true, write_options.lossy_text_encoding)?
				.iter(),
		);
		bytes.extend(encoding.encode(content, false, write_options.lossy_text_encoding)?);

		Ok(bytes)
	}
}

/// An `ID3v2` comment frame
///
/// Similar to `TXXX` and `WXXX` frames, comments are told apart by their descriptions.
#[derive(Clone, Debug, Eq)]
pub struct CommentFrame<'a> {
	pub(crate) header: FrameHeader<'a>,
	/// The encoding of the description and comment text
	pub encoding: TextEncoding,
	/// ISO-639-2 language code (3 bytes)
	pub language: Lang,
	/// Unique content description
	pub description: Cow<'a, str>,
	/// The actual frame content
	pub content: Cow<'a, str>,
}

impl PartialEq for CommentFrame<'_> {
	fn eq(&self, other: &Self) -> bool {
		self.language == other.language && self.description == other.description
	}
}

impl Hash for CommentFrame<'_> {
	fn hash<H: Hasher>(&self, state: &mut H) {
		self.language.hash(state);
		self.description.hash(state);
	}
}

impl FrameConstraints for CommentFrame<'_> {
	const MIN_CONTENT_SIZE_V2: u32 = <LanguageFrame as FrameConstraints>::MIN_CONTENT_SIZE_V2;
	const MIN_CONTENT_SIZE_V3: u32 = <LanguageFrame as FrameConstraints>::MIN_CONTENT_SIZE_V3;
	const MIN_CONTENT_SIZE_V4: u32 = <LanguageFrame as FrameConstraints>::MIN_CONTENT_SIZE_V4;
}

impl<'a> CommentFrame<'a> {
	const FRAME_ID: FrameId<'static> = FrameId::Valid(Cow::Borrowed("COMM"));

	/// Create a new [`CommentFrame`]
	pub fn new(
		encoding: TextEncoding,
		language: Lang,
		description: impl Into<Cow<'a, str>>,
		content: impl Into<Cow<'a, str>>,
	) -> Self {
		let header = FrameHeader::new(Self::FRAME_ID, FrameFlags::default());
		Self {
			header,
			encoding,
			language,
			description: description.into(),
			content: content.into(),
		}
	}

	/// Get the ID for the frame
	pub fn id(&self) -> FrameId<'_> {
		Self::FRAME_ID
	}

	/// Get the flags for the frame
	pub fn flags(&self) -> FrameFlags {
		self.header.flags
	}

	/// Set the flags for the frame
	pub fn set_flags(&mut self, flags: FrameFlags) {
		self.header.flags = flags;
	}

	/// Read a [`CommentFrame`] from a slice
	///
	/// NOTE: This expects the frame header to have already been skipped
	///
	/// # Errors
	///
	/// * Unable to decode the text
	///
	/// ID3v2.2:
	///
	/// * The encoding is not [`TextEncoding::Latin1`] or [`TextEncoding::UTF16`]
	pub fn parse<R>(
		reader: &mut R,
		parse_mode: ParsingMode,
		frame_flags: FrameFlags,
		version: Id3v2Version,
	) -> Result<Option<Self>, FrameParseError>
	where
		R: Read,
	{
		let language_frame = match LanguageFrame::parse(reader, parse_mode, version) {
			Ok(Some(frame)) => frame,
			Ok(None) => return Ok(None),
			Err(mut e) => {
				e.set_id(Self::FRAME_ID);
				return Err(e);
			},
		};

		let header = FrameHeader::new(Self::FRAME_ID, frame_flags);
		Ok(Some(Self {
			header,
			encoding: language_frame.encoding,
			language: language_frame.language,
			description: Cow::Owned(language_frame.description),
			content: Cow::Owned(language_frame.content),
		}))
	}

	/// Convert a [`CommentFrame`] to a byte vec
	///
	/// NOTE: This does not include a frame header
	///
	/// # Errors
	///
	/// * `language` is not exactly 3 bytes
	/// * `language` contains invalid characters (Only `'a'..='z'` and `'A'..='Z'` allowed)
	pub fn as_bytes(&self, write_options: WriteOptions) -> Result<Vec<u8>, FrameEncodingError> {
		LanguageFrame::create_bytes(
			self.encoding,
			self.language,
			&self.description,
			&self.content,
			write_options,
		)
	}
}

impl CommentFrame<'_> {
	pub(crate) fn borrow(&self) -> CommentFrame<'_> {
		CommentFrame {
			header: self.header.borrow(),
			encoding: self.encoding,
			language: self.language,
			description: Cow::Borrowed(&self.description),
			content: Cow::Borrowed(&self.content),
		}
	}
}

/// An `ID3v2` unsynchronized lyrics/text frame
///
/// Similar to `TXXX` and `WXXX` frames, USLT frames are told apart by their descriptions.
#[derive(Clone, Debug, Eq)]
pub struct UnsynchronizedTextFrame<'a> {
	pub(crate) header: FrameHeader<'a>,
	/// The encoding of the description and content
	pub encoding: TextEncoding,
	/// ISO-639-2 language code (3 bytes)
	pub language: Lang,
	/// Unique content description
	pub description: Cow<'a, str>,
	/// The actual frame content
	pub content: Cow<'a, str>,
}

impl PartialEq for UnsynchronizedTextFrame<'_> {
	fn eq(&self, other: &Self) -> bool {
		self.language == other.language && self.description == other.description
	}
}

impl Hash for UnsynchronizedTextFrame<'_> {
	fn hash<H: Hasher>(&self, state: &mut H) {
		self.language.hash(state);
		self.description.hash(state);
	}
}

impl FrameConstraints for UnsynchronizedTextFrame<'_> {
	const MIN_CONTENT_SIZE_V2: u32 = <LanguageFrame as FrameConstraints>::MIN_CONTENT_SIZE_V2;
	const MIN_CONTENT_SIZE_V3: u32 = <LanguageFrame as FrameConstraints>::MIN_CONTENT_SIZE_V3;
	const MIN_CONTENT_SIZE_V4: u32 = <LanguageFrame as FrameConstraints>::MIN_CONTENT_SIZE_V4;
}

impl<'a> UnsynchronizedTextFrame<'a> {
	const FRAME_ID: FrameId<'static> = FrameId::Valid(Cow::Borrowed("USLT"));

	/// Create a new [`UnsynchronizedTextFrame`]
	pub fn new(
		encoding: TextEncoding,
		language: Lang,
		description: impl Into<Cow<'a, str>>,
		content: impl Into<Cow<'a, str>>,
	) -> Self {
		let header = FrameHeader::new(Self::FRAME_ID, FrameFlags::default());
		Self {
			header,
			encoding,
			language,
			description: description.into(),
			content: content.into(),
		}
	}

	/// Get the ID for the frame
	pub fn id(&self) -> FrameId<'_> {
		Self::FRAME_ID
	}

	/// Get the flags for the frame
	pub fn flags(&self) -> FrameFlags {
		self.header.flags
	}

	/// Set the flags for the frame
	pub fn set_flags(&mut self, flags: FrameFlags) {
		self.header.flags = flags;
	}

	/// Read a [`UnsynchronizedTextFrame`] from a slice
	///
	/// NOTE: This expects the frame header to have already been skipped
	///
	/// # Errors
	///
	/// * Unable to decode the text
	///
	/// ID3v2.2:
	///
	/// * The encoding is not [`TextEncoding::Latin1`] or [`TextEncoding::UTF16`]
	pub fn parse<R>(
		reader: &mut R,
		parse_mode: ParsingMode,
		frame_flags: FrameFlags,
		version: Id3v2Version,
	) -> Result<Option<Self>, FrameParseError>
	where
		R: Read,
	{
		let language_frame = match LanguageFrame::parse(reader, parse_mode, version) {
			Ok(Some(frame)) => frame,
			Ok(None) => return Ok(None),
			Err(mut e) => {
				e.set_id(Self::FRAME_ID);
				return Err(e);
			},
		};

		let header = FrameHeader::new(Self::FRAME_ID, frame_flags);
		Ok(Some(Self {
			header,
			encoding: language_frame.encoding,
			language: language_frame.language,
			description: Cow::Owned(language_frame.description),
			content: Cow::Owned(language_frame.content),
		}))
	}

	/// Convert a [`UnsynchronizedTextFrame`] to a byte vec
	///
	/// NOTE: This does not include a frame header
	///
	/// # Errors
	///
	/// * `language` is not exactly 3 bytes
	/// * `language` contains invalid characters (Only `'a'..='z'` and `'A'..='Z'` allowed)
	pub fn as_bytes(&self, write_options: WriteOptions) -> Result<Vec<u8>, FrameEncodingError> {
		LanguageFrame::create_bytes(
			self.encoding,
			self.language,
			&self.description,
			&self.content,
			write_options,
		)
	}
}

impl UnsynchronizedTextFrame<'_> {
	pub(crate) fn borrow(&self) -> UnsynchronizedTextFrame<'_> {
		UnsynchronizedTextFrame {
			header: self.header.borrow(),
			encoding: self.encoding,
			language: self.language,
			description: Cow::Borrowed(&self.description),
			content: Cow::Borrowed(&self.content),
		}
	}
}
