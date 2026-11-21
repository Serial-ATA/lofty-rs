//! DFF file/tag error types

use crate::error::FileParseError;
use crate::file::FileType;

use lofty_attr::LoftyError;

/// Failed to parse a [`DffFile`]
///
/// [`DffFile`]: crate::iff::dff::DffFile
#[derive(LoftyError)]
#[error(message = "failed to parse DFF file")]
pub struct DffParseError {
	#[error(from(
		std::io::Error,
		crate::error::TagParseError,
		crate::iff::error::ChunkParseError,
		crate::error::SizeMismatchError,
		crate::error::UnknownFormatError,
	))]
	source: Box<dyn core::error::Error + Send + Sync + 'static>,
}

impl DffParseError {
	pub(super) fn message(message: &'static str) -> Self {
		Self {
			source: message.into(),
		}
	}
}

impl From<DffParseError> for FileParseError {
	fn from(input: DffParseError) -> FileParseError {
		Self::new(FileType::Dff, input.source)
	}
}
