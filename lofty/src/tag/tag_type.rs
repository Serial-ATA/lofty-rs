use super::{Tag, utils};
use crate::config::WriteOptions;
use crate::error::{FileEncodingError, UnsupportedTagError};
use crate::io::{FileLike, VerifiedFile};

use std::fs::OpenOptions;
use std::path::Path;

/// Describes how a [`TagType`] is supported in a given [`FileType`]
///
/// See [`FileType::tag_support()`]
///
/// [`FileType`]: crate::file::FileType
/// [`FileType::tag_support()`]: crate::file::FileType::tag_support
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum TagSupport {
	/// The tag isn't supported in this [`FileType`]
	///
	/// [`FileType`]: crate::file::FileType
	Unsupported,
	/// The tag type can be *read* from this [`FileType`], but cannot be written back to it.
	///
	/// For example, ID3v2 tags can be read from, but not written to FLAC files.
	///
	/// [`FileType`]: crate::file::FileType
	ReadOnly,
	/// The tag type can be both read from and written to this [`FileType`].
	///
	/// [`FileType`]: crate::file::FileType
	ReadWrite,
}

impl TagSupport {
	/// Whether the tag type can be read from the file.
	///
	/// This is `true` for both [`TagSupport::ReadOnly`] and [`TagSupport::ReadWrite`].
	///
	/// # Example
	///
	/// ```rust
	/// use lofty::file::FileType;
	/// use lofty::tag::TagType;
	///
	/// // APE files support reading and writing APE tags
	/// assert!(FileType::Ape.tag_support(TagType::Ape).is_readable());
	/// assert!(FileType::Ape.tag_support(TagType::Ape).is_writable());
	///
	/// // FLAC files only support *reading* ID3v2
	/// assert!(FileType::Flac.tag_support(TagType::Id3v2).is_readable());
	/// assert!(!FileType::Flac.tag_support(TagType::Id3v2).is_writable());
	///
	/// // And WAV files don't support Vorbis Comments at all
	/// assert!(
	/// 	!FileType::Wav
	/// 		.tag_support(TagType::VorbisComments)
	/// 		.is_readable()
	/// );
	/// ```
	pub fn is_readable(self) -> bool {
		matches!(self, Self::ReadOnly | Self::ReadWrite)
	}

	/// Whether the tag type can be written to the file.
	///
	/// This is only `true` for [`TagSupport::ReadWrite`].
	///
	/// # Example
	///
	/// ```rust
	/// use lofty::file::FileType;
	/// use lofty::tag::TagType;
	///
	/// // APE files support reading and writing APE tags
	/// assert!(FileType::Ape.tag_support(TagType::Ape).is_readable());
	/// assert!(FileType::Ape.tag_support(TagType::Ape).is_writable());
	///
	/// // FLAC files only support *reading* ID3v2
	/// assert!(FileType::Flac.tag_support(TagType::Id3v2).is_readable());
	/// assert!(!FileType::Flac.tag_support(TagType::Id3v2).is_writable());
	///
	/// // And WAV files don't support Vorbis Comments at all
	/// assert!(
	/// 	!FileType::Wav
	/// 		.tag_support(TagType::VorbisComments)
	/// 		.is_readable()
	/// );
	/// assert!(
	/// 	!FileType::Wav
	/// 		.tag_support(TagType::VorbisComments)
	/// 		.is_writable()
	/// );
	/// ```
	pub fn is_writable(self) -> bool {
		matches!(self, Self::ReadWrite)
	}
}

/// The tag's format
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
#[allow(clippy::unsafe_derive_deserialize)]
#[non_exhaustive]
pub enum TagType {
	/// This covers both APEv1 and APEv2 as it doesn't matter much
	Ape,
	/// Represents DFF text chunks
	DffText,
	/// Represents an ID3v1 tag
	Id3v1,
	/// This covers all ID3v2 versions since they all get upgraded to ID3v2.4
	Id3v2,
	/// Represents a Lyrics3 (v1) tag
	Lyrics3,
	/// Represents a Lyrics3 (v2) tag
	Lyrics3v2,
	/// Represents an MP4 ilst atom
	Mp4Ilst,
	/// Represents vorbis comments
	VorbisComments,
	/// Represents a RIFF INFO LIST
	RiffInfo,
	/// Represents AIFF text chunks
	AiffText,
}

impl TagType {
	/// This is **NOT** a public API
	#[doc(hidden)]
	pub const VARIANTS: &[Self] = {
		match TagType::Ape {
			TagType::Ape
			| TagType::DffText
			| TagType::Id3v1
			| TagType::Id3v2
			| TagType::Lyrics3
			| TagType::Lyrics3v2
			| TagType::Mp4Ilst
			| TagType::VorbisComments
			| TagType::RiffInfo
			| TagType::AiffText => {},
		}

		&[
			TagType::Ape,
			TagType::DffText,
			TagType::Id3v1,
			TagType::Id3v2,
			TagType::Lyrics3,
			TagType::Lyrics3v2,
			TagType::Mp4Ilst,
			TagType::VorbisComments,
			TagType::RiffInfo,
			TagType::AiffText,
		]
	};

	/// Whether this [`TagType`] conflicts with `other`
	///
	/// Conflicting tag types cannot be written to the same file. One will need to be removed.
	///
	/// # Examples
	///
	/// ```rust
	/// use lofty::tag::TagType;
	///
	/// assert!(TagType::Lyrics3v2.conflicts_with(TagType::Lyrics3));
	/// assert!(!TagType::Ape.conflicts_with(TagType::Id3v2));
	/// ```
	pub const fn conflicts_with(self, other: Self) -> bool {
		match self {
			TagType::Ape => crate::ape::ApeTag::conflicts_with(other),
			TagType::DffText => crate::iff::dff::DffTextChunks::conflicts_with(other),
			TagType::Id3v1 => crate::id3::v1::Id3v1Tag::conflicts_with(other),
			TagType::Id3v2 => crate::id3::v2::Id3v2Tag::conflicts_with(other),
			TagType::Lyrics3 => crate::id3::lyrics3::v1::Lyrics3Tag::conflicts_with(other),
			TagType::Lyrics3v2 => crate::id3::lyrics3::v2::Lyrics3v2Tag::conflicts_with(other),
			TagType::Mp4Ilst => crate::mp4::Ilst::conflicts_with(other),
			TagType::VorbisComments => crate::ogg::tag::VorbisComments::conflicts_with(other),
			TagType::RiffInfo => crate::iff::wav::RiffInfoList::conflicts_with(other),
			TagType::AiffText => crate::iff::aiff::AiffTextChunks::conflicts_with(other),
		}
	}

	/// Remove a tag from a [`Path`]
	///
	/// # Errors
	///
	/// See [`TagType::remove_from`]
	pub fn remove_from_path(
		&self,
		path: impl AsRef<Path>,
		write_options: WriteOptions,
	) -> Result<(), FileEncodingError> {
		let file =
			VerifiedFile::new_from_path(path.as_ref(), OpenOptions::new().read(true).write(true))?;
		self.do_remove(file, write_options)
	}

	#[allow(clippy::shadow_unrelated)]
	/// Remove a tag from a [`FileLike`]
	///
	/// # Errors
	///
	/// * It is unable to guess the file format
	/// * The format doesn't support the tag
	/// * It is unable to write to the file
	pub fn remove_from<F>(
		&self,
		file: &mut F,
		write_options: WriteOptions,
	) -> Result<(), FileEncodingError>
	where
		F: FileLike,
	{
		let file = VerifiedFile::new(file, write_options.parse_options)?;
		self.do_remove(file, write_options)
	}

	fn do_remove<F>(
		self,
		file: VerifiedFile<'_, F>,
		write_options: WriteOptions,
	) -> Result<(), FileEncodingError>
	where
		F: FileLike,
	{
		// Read-only tags are always removable
		if !file.format().tag_support(self).is_readable() {
			return Err(UnsupportedTagError.into());
		}

		utils::write_tag(&Tag::new(self), file, write_options)
	}
}
