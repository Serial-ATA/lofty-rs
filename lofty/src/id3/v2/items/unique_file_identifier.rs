use super::FrameConstraints;
use crate::config::{ParsingMode, WriteOptions};
use crate::id3::v2::error::FrameParseError;
use crate::id3::v2::frame::error::FrameEncodingError;
use crate::id3::v2::{FrameFlags, FrameHeader, FrameId};
use crate::util::text::{TextDecodeOptions, TextEncoding, decode_text};

use std::borrow::Cow;
use std::hash::{Hash, Hasher};
use std::io::Read;

const FRAME_ID: FrameId<'static> = FrameId::Valid(Cow::Borrowed("UFID"));

/// An `ID3v2` unique file identifier frame (UFID).
#[derive(Clone, Debug, Eq)]
pub struct UniqueFileIdentifierFrame<'a> {
	pub(crate) header: FrameHeader<'a>,
	/// The non-empty owner of the identifier.
	pub owner: Cow<'a, str>,
	/// The binary payload with up to 64 bytes of data.
	pub identifier: Cow<'a, [u8]>,
}

impl PartialEq for UniqueFileIdentifierFrame<'_> {
	fn eq(&self, other: &Self) -> bool {
		self.owner == other.owner
	}
}

impl Hash for UniqueFileIdentifierFrame<'_> {
	fn hash<H: Hasher>(&self, state: &mut H) {
		self.owner.hash(state);
	}
}

impl FrameConstraints for UniqueFileIdentifierFrame<'_> {
	const MIN_CONTENT_SIZE_V2: u32 = <Self as FrameConstraints>::MIN_CONTENT_SIZE_V4;
	const MIN_CONTENT_SIZE_V3: u32 = <Self as FrameConstraints>::MIN_CONTENT_SIZE_V4;

	// Owner (1)
	const MIN_CONTENT_SIZE_V4: u32 = 1;
}

impl<'a> UniqueFileIdentifierFrame<'a> {
	/// Create a new [`UniqueFileIdentifierFrame`]
	pub fn new(owner: impl Into<Cow<'a, str>>, identifier: impl Into<Cow<'a, [u8]>>) -> Self {
		let header = FrameHeader::new(FRAME_ID, FrameFlags::default());
		Self {
			header,
			owner: owner.into(),
			identifier: identifier.into(),
		}
	}

	/// Get the ID for the frame
	pub fn id(&self) -> FrameId<'_> {
		FRAME_ID
	}

	/// Get the flags for the frame
	pub fn flags(&self) -> FrameFlags {
		self.header.flags
	}

	/// Set the flags for the frame
	pub fn set_flags(&mut self, flags: FrameFlags) {
		self.header.flags = flags;
	}

	/// Decode the frame contents from bytes
	///
	/// # Errors
	///
	/// Owner is missing or improperly encoded
	pub fn parse<R>(
		reader: &mut R,
		parse_mode: ParsingMode,
		frame_flags: FrameFlags,
	) -> Result<Option<Self>, FrameParseError>
	where
		R: Read,
	{
		fn parse_inner<'a, R>(
			reader: &mut R,
			parse_mode: ParsingMode,
			frame_flags: FrameFlags,
		) -> Result<Option<UniqueFileIdentifierFrame<'a>>, FrameParseError>
		where
			R: Read,
		{
			let owner_decode_result = decode_text(
				reader,
				TextDecodeOptions::new(parse_mode)
					.encoding(TextEncoding::Latin1)
					.terminated(true),
			)?;

			let owner;
			match owner_decode_result.text_or_none() {
				Some(valid) => owner = valid,
				None if parse_mode == ParsingMode::BestAttempt => {
					owner = String::new();
				},
				None => return Err(FrameParseError::message(None, "empty owner field")),
			}

			let mut identifier = Vec::new();
			reader.read_to_end(&mut identifier)?;

			let header = FrameHeader::new(FRAME_ID, frame_flags);
			Ok(Some(UniqueFileIdentifierFrame {
				header,
				owner: Cow::Owned(owner),
				identifier: Cow::Owned(identifier),
			}))
		}

		parse_inner(reader, parse_mode, frame_flags).map_err(|mut e| {
			e.set_id(FRAME_ID);
			e
		})
	}

	/// Encode the frame contents as bytes
	///
	/// # Errors
	///
	/// If [`WriteOptions::lossy_text_encoding()`] is disabled and the `owner` cannot be Latin-1 encoded.
	pub fn as_bytes(&self, write_options: WriteOptions) -> Result<Vec<u8>, FrameEncodingError> {
		let Self {
			owner, identifier, ..
		} = self;

		let mut content = Vec::with_capacity(owner.len() + 1 + identifier.len());
		content.extend(TextEncoding::Latin1.encode(
			owner,
			true,
			write_options.lossy_text_encoding,
		)?);
		content.extend_from_slice(identifier);

		Ok(content)
	}
}

impl UniqueFileIdentifierFrame<'_> {
	pub(crate) fn borrow(&self) -> UniqueFileIdentifierFrame<'_> {
		UniqueFileIdentifierFrame {
			header: self.header.borrow(),
			owner: Cow::Borrowed(&self.owner),
			identifier: Cow::Borrowed(&self.identifier),
		}
	}
}

#[cfg(test)]
mod tests {
	use crate::config::WriteOptions;
	use crate::id3::v2::FrameFlags;

	#[test_log::test]
	fn issue_204_invalid_ufid_parsing_mode_best_attempt() {
		use crate::config::ParsingMode;
		use crate::id3::v2::UniqueFileIdentifierFrame;

		let ufid_no_owner = UniqueFileIdentifierFrame::new("", vec![0]);

		let bytes = ufid_no_owner.as_bytes(WriteOptions::default()).unwrap();

		assert!(
			UniqueFileIdentifierFrame::parse(
				&mut &bytes[..],
				ParsingMode::Strict,
				FrameFlags::default(),
			)
			.is_err()
		);
		assert!(
			UniqueFileIdentifierFrame::parse(
				&mut &bytes[..],
				ParsingMode::BestAttempt,
				FrameFlags::default(),
			)
			.is_ok()
		);
	}
}
