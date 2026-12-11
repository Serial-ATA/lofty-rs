use super::FrameConstraints;
use crate::config::{ParsingMode, WriteOptions};
use crate::id3::v2::error::FrameParseError;
use crate::id3::v2::frame::error::FrameEncodingError;
use crate::id3::v2::{FrameFlags, FrameHeader, FrameId};
use crate::tag::TagType;
use crate::util::alloc::VecFallibleCapacity;
use crate::util::text::{TextDecodeOptions, TextEncoding, decode_text};

use std::borrow::Cow;
use std::hash::{Hash, Hasher};
use std::io::Read;

use byteorder::ReadBytesExt;

const FRAME_ID: FrameId<'static> = FrameId::Valid(Cow::Borrowed("POPM"));

/// The contents of a popularimeter ("POPM") frame
///
/// A tag can contain multiple "POPM" frames, but there must only be
/// one with the same email address.
#[derive(Clone, Debug, Eq)]
pub struct PopularimeterFrame<'a> {
	pub(crate) header: FrameHeader<'a>,
	/// An email address of the user performing the rating
	pub email: Cow<'a, str>,
	/// A rating of 1-255, where 1 is the worst and 255 is the best.
	/// A rating of 0 is unknown.
	///
	/// For mapping this value to a star rating see: <https://en.wikipedia.org/wiki/ID3#ID3v2_star_rating_tag_issue>
	pub rating: u8,
	/// A play counter for the user. It is to be incremented each time the file is played.
	///
	/// This is a `u64` for simplicity. It may change if it becomes an issue.
	pub counter: u64,
}

impl PartialEq for PopularimeterFrame<'_> {
	fn eq(&self, other: &Self) -> bool {
		self.email == other.email
	}
}

impl Hash for PopularimeterFrame<'_> {
	fn hash<H: Hasher>(&self, state: &mut H) {
		self.email.hash(state);
	}
}

impl FrameConstraints for PopularimeterFrame<'_> {
	const MIN_CONTENT_SIZE_V2: u32 = <Self as FrameConstraints>::MIN_CONTENT_SIZE_V4;
	const MIN_CONTENT_SIZE_V3: u32 = <Self as FrameConstraints>::MIN_CONTENT_SIZE_V4;

	// Email terminator (1)
	// Rating (1)
	// Play counter (optional)
	const MIN_CONTENT_SIZE_V4: u32 = 2;
}

impl<'a> PopularimeterFrame<'a> {
	/// Create a new [`PopularimeterFrame`]
	pub fn new(email: impl Into<Cow<'a, str>>, rating: u8, counter: u64) -> Self {
		let header = FrameHeader::new(FRAME_ID, FrameFlags::default());
		Self {
			header,
			email: email.into(),
			rating,
			counter,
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

	/// Convert ID3v2 POPM frame bytes into a [`PopularimeterFrame`].
	///
	/// # Errors
	///
	/// * Email is improperly encoded
	/// * `bytes` doesn't contain enough data
	pub fn parse<R>(
		reader: &mut R,
		parse_mode: ParsingMode,
		frame_flags: FrameFlags,
	) -> Result<Self, FrameParseError>
	where
		R: Read,
	{
		fn parse_inner<'a, R>(
			reader: &mut R,
			parse_mode: ParsingMode,
			frame_flags: FrameFlags,
		) -> Result<PopularimeterFrame<'a>, FrameParseError>
		where
			R: Read,
		{
			let email = decode_text(
				reader,
				TextDecodeOptions::new(parse_mode)
					.encoding(TextEncoding::Latin1)
					.terminated(true),
			)?;
			let rating = reader.read_u8()?;

			let mut counter_content = Vec::new();
			reader.read_to_end(&mut counter_content)?;

			let counter;
			let remaining_size = counter_content.len();
			if remaining_size > 8 {
				counter = u64::MAX;
			} else {
				let mut counter_bytes = [0; 8];
				let counter_start_pos = 8 - remaining_size;

				counter_bytes[counter_start_pos..].copy_from_slice(&counter_content);
				counter = u64::from_be_bytes(counter_bytes);
			}

			let header = FrameHeader::new(FRAME_ID, frame_flags);
			Ok(PopularimeterFrame {
				header,
				email: Cow::Owned(email.content),
				rating,
				counter,
			})
		}

		parse_inner(reader, parse_mode, frame_flags).map_err(|mut e| {
			e.set_id(FRAME_ID);
			e
		})
	}

	/// Convert a [`PopularimeterFrame`] into an ID3v2 POPM frame byte Vec
	///
	/// NOTE: This does not include a frame header
	///
	/// # Errors
	///
	/// * The resulting [`Vec`] exceeds [`GlobalOptions::allocation_limit`](crate::config::GlobalOptions::allocation_limit)
	pub fn as_bytes(&self, write_options: WriteOptions) -> Result<Vec<u8>, FrameEncodingError> {
		let mut content = Vec::try_with_capacity_stable(self.email.len() + 9)?;
		content.extend(TextEncoding::Latin1.encode(
			&self.email,
			true,
			write_options.lossy_text_encoding,
		)?);
		content.push(self.rating);

		// When the counter reaches all one's, one byte is inserted in front of the counter
		// thus making the counter eight bits bigger in the same away as the play counter ("PCNT")
		//
		// $xx xx xx xx (xx ...)
		if let Ok(counter) = u32::try_from(self.counter) {
			content.extend(counter.to_be_bytes())
		} else {
			let counter_bytes = self.counter.to_be_bytes();
			let i = counter_bytes.iter().position(|b| *b != 0).unwrap_or(4);

			content.extend(&counter_bytes[i..]);
		}

		Ok(content)
	}
}

impl PopularimeterFrame<'_> {
	pub(crate) fn borrow(&self) -> PopularimeterFrame<'_> {
		PopularimeterFrame {
			header: self.header.borrow(),
			email: Cow::Borrowed(&self.email),
			rating: self.rating,
			counter: self.counter,
		}
	}
}

impl<'a> From<crate::tag::items::popularimeter::Popularimeter<'a>> for PopularimeterFrame<'a> {
	fn from(item: crate::tag::items::popularimeter::Popularimeter<'a>) -> Self {
		let rating = item.mapped_value(TagType::Id3v2);
		Self {
			header: FrameHeader::new(FRAME_ID, FrameFlags::default()),
			email: item.email.unwrap_or(Cow::Borrowed("")),
			rating,
			counter: item.play_counter,
		}
	}
}

#[cfg(test)]
mod tests {
	use crate::config::WriteOptions;
	use crate::id3::v2::items::popularimeter::PopularimeterFrame;

	fn test_popm(popm: &PopularimeterFrame<'_>) {
		let email = popm.email.clone();
		let rating = popm.rating;
		let counter = popm.counter;

		let popm_bytes = popm.as_bytes(WriteOptions::default()).unwrap();
		assert_eq!(&popm_bytes[..email.len()], email.as_bytes());
		assert_eq!(popm_bytes[email.len()], 0);
		assert_eq!(popm_bytes[email.len() + 1], rating);

		let counter_len = if u32::try_from(counter).is_ok() {
			4
		} else {
			let counter_bytes = counter.to_be_bytes();
			let i = counter_bytes.iter().position(|b| *b != 0).unwrap_or(4);
			counter_bytes.len() - i
		};

		assert_eq!(popm_bytes[email.len() + 2..].len(), counter_len);
	}

	fn popm_tag(version: u8, content: &[u8]) -> Vec<u8> {
		let size = u32::try_from(content.len()).unwrap();
		let mut frame = b"POPM".to_vec();
		// Sizes used here are < 128, so synchsafe and plain encodings coincide
		frame.extend(size.to_be_bytes());
		frame.extend([0, 0]);
		frame.extend_from_slice(content);

		let mut tag = b"ID3".to_vec();
		tag.push(version);
		tag.extend([0, 0]);
		tag.extend(u32::try_from(frame.len()).unwrap().to_be_bytes());
		tag.extend(frame);
		tag
	}

	fn parse_popm_tag(
		bytes: &[u8],
	) -> Result<crate::id3::v2::Id3v2Tag, crate::id3::v2::error::Id3v2ParseError> {
		use crate::config::ParseOptions;
		use crate::id3::v2::header::Id3v2Header;

		use std::io::Cursor;

		let options = ParseOptions::new().parsing_mode(crate::config::ParsingMode::Strict);
		let mut reader = Cursor::new(bytes);
		let header = Id3v2Header::parse(&mut reader, options)?;
		crate::id3::v2::read::parse_id3v2(&mut reader, header, options)
	}

	#[test_log::test]
	fn write_popm() {
		let popm_u32_boundary = PopularimeterFrame::new("foo@bar.com", 255, u64::from(u32::MAX));
		test_popm(&popm_u32_boundary);

		let popm_u40 = PopularimeterFrame::new("baz@qux.com", 196, u64::from(u32::MAX) + 1);
		test_popm(&popm_u40);
	}

	#[test_log::test]
	fn parse_popm_without_counter() {
		use crate::id3::v2::Frame;

		// The play counter is optional, so email + rating alone must parse.
		// Both cases are < 6 bytes total, which the old minimum rejected.
		for version in [3, 4] {
			for (content, email) in [
				(b"\x00\x05".as_slice(), ""),
				(b"a@b\x00\x05".as_slice(), "a@b"),
			] {
				let tag = parse_popm_tag(&popm_tag(version, content)).unwrap();

				let Some(Frame::Popularimeter(popm)) = tag.iter().next() else {
					panic!("expected a POPM frame");
				};
				assert_eq!(popm.email, email);
				assert_eq!(popm.rating, 5);
				assert_eq!(popm.counter, 0);
			}

			// Email terminator without a rating byte is still undersized
			let err = parse_popm_tag(&popm_tag(version, b"\x00")).unwrap_err();
			let mut chain = err.to_string();
			let mut source = std::error::Error::source(&err);
			while let Some(s) = source {
				chain.push_str(": ");
				chain.push_str(&s.to_string());
				source = s.source();
			}
			assert!(
				chain.contains("expected 2 bytes"),
				"unexpected error: {chain}"
			);
		}
	}
}
