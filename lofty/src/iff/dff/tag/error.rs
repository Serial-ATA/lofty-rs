use crate::error::{TagEncodingError, TagParseError};
use crate::tag::TagType;

use lofty_attr::LoftyError;

/// Internal concrete variant of [`TagParseError`] for conversions
#[derive(LoftyError)]
#[error(message = "failed to parse DFF text chunks tag")]
pub struct DffTextChunksParseError {
	#[error(from(std::io::Error, crate::iff::error::ChunkParseError,))]
	source: Box<dyn core::error::Error + Send + Sync + 'static>,
}

impl DffTextChunksParseError {
	pub(crate) fn message(message: &'static str) -> Self {
		Self {
			source: message.into(),
		}
	}
}

impl From<DffTextChunksParseError> for TagParseError {
	fn from(input: DffTextChunksParseError) -> Self {
		TagParseError::new(TagType::DffText, input.source)
	}
}

/// Internal concrete variant of [`TagEncodingError`] for conversions
#[derive(LoftyError)]
#[error(message = "failed to write DFF text chunks tag")]
pub(crate) struct DffTextChunksEncodingError {
	#[error(from(
		std::io::Error,
		crate::iff::error::ChunkParseError,
		crate::error::TooMuchDataError
	))]
	source: Box<dyn core::error::Error + Send + Sync + 'static>,
}

impl From<DffTextChunksEncodingError> for TagEncodingError {
	fn from(input: DffTextChunksEncodingError) -> Self {
		TagEncodingError::new(TagType::DffText, input.source)
	}
}
