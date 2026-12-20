use crate::config::WriteOptions;
use crate::error::{FileEncodingError, TagEncodingError, UnsupportedTagError};
use crate::io::{FileLike, VerifiedFile};
use crate::tag::{Accessor, Tag, TagSupport, TagType};

use std::fs::OpenOptions;
use std::path::Path;

/// A set of common methods between tags
///
/// This provides a set of methods to make interaction with all tags a similar
/// experience.
#[expect(private_bounds, reason = "`TagWriteExt` is internal")]
pub trait TagExt: Accessor + TagWriteExt + Into<Tag> + Sized + private::Sealed {
	/// The type of key used in the tag for non-mutating functions
	type RefKey<'a>
	where
		Self: 'a;

	#[doc(hidden)]
	fn tag_type(&self) -> TagType;

	/// Returns the number of items in the tag
	///
	/// This will also include any extras, such as pictures.
	///
	/// # Example
	///
	/// ```rust
	/// use lofty::tag::{Accessor, ItemKey, Tag, TagExt};
	/// # let tag_type = lofty::tag::TagType::Id3v2;
	///
	/// let mut tag = Tag::new(tag_type);
	/// assert_eq!(tag.len(), 0);
	///
	/// tag.set_artist(String::from("Foo artist"));
	/// assert_eq!(tag.len(), 1);
	/// ```
	fn len(&self) -> usize;

	/// Whether the tag contains an item with the key
	///
	/// # Example
	///
	/// ```rust
	/// use lofty::tag::{Accessor, ItemKey, Tag, TagExt};
	/// # let tag_type = lofty::tag::TagType::Id3v2;
	///
	/// let mut tag = Tag::new(tag_type);
	/// assert!(tag.is_empty());
	///
	/// tag.set_artist(String::from("Foo artist"));
	/// assert!(tag.contains(ItemKey::TrackArtist));
	/// ```
	fn contains<'a>(&'a self, key: Self::RefKey<'a>) -> bool;

	/// Whether the tag has any items
	///
	/// # Example
	///
	/// ```rust
	/// use lofty::tag::{Accessor, Tag, TagExt};
	/// # let tag_type = lofty::tag::TagType::Id3v2;
	///
	/// let mut tag = Tag::new(tag_type);
	/// assert!(tag.is_empty());
	///
	/// tag.set_artist(String::from("Foo artist"));
	/// assert!(!tag.is_empty());
	/// ```
	fn is_empty(&self) -> bool;

	/// Save the tag to a path
	///
	/// # Errors
	///
	/// * Path doesn't exist
	/// * Path is not writable
	/// * See [`TagExt::save_to`]
	fn save_to_path<P: AsRef<Path>>(
		&self,
		path: P,
		write_options: WriteOptions,
	) -> std::result::Result<(), FileEncodingError> {
		let file =
			VerifiedFile::new_from_path(path.as_ref(), OpenOptions::new().read(true).write(true))?;
		do_save(self, file, write_options)
	}

	/// Save the tag to a [`FileLike`]
	///
	/// # Errors
	///
	/// * The file format could not be determined
	/// * Attempting to write a tag to a format that does not support it.
	fn save_to<F>(
		&self,
		file: &mut F,
		write_options: WriteOptions,
	) -> std::result::Result<(), FileEncodingError>
	where
		F: FileLike,
	{
		let file = VerifiedFile::new(file, write_options.parse_options)?;
		do_save(self, file, write_options)
	}

	#[allow(clippy::missing_errors_doc)]
	/// Dump the tag to a writer
	///
	/// This will only write the tag, it will not produce a usable file.
	fn dump_to<W: std::io::Write>(
		&self,
		writer: &mut W,
		write_options: WriteOptions,
	) -> std::result::Result<(), TagEncodingError>;

	/// Remove a tag from a [`Path`]
	///
	/// # Errors
	///
	/// See [`TagExt::remove_from`]
	fn remove_from_path<P: AsRef<Path>>(
		&self,
		path: P,
		write_options: WriteOptions,
	) -> std::result::Result<(), FileEncodingError> {
		self.tag_type().remove_from_path(path, write_options)
	}

	/// Remove a tag from a [`FileLike`]
	///
	/// # Errors
	///
	/// * It is unable to guess the file format
	/// * The format doesn't support the tag
	/// * It is unable to write to the file
	fn remove_from<F>(
		&self,
		file: &mut F,
		write_options: WriteOptions,
	) -> std::result::Result<(), FileEncodingError>
	where
		F: FileLike,
	{
		self.tag_type().remove_from(file, write_options)
	}

	/// Clear the tag, removing all items
	///
	/// NOTE: This will **not** remove any format-specific extras, such as flags
	fn clear(&mut self);
}

fn do_save<T, F>(
	tag: &T,
	file: VerifiedFile<'_, F>,
	write_options: WriteOptions,
) -> std::result::Result<(), FileEncodingError>
where
	T: TagExt,
	F: FileLike,
{
	// Empty tag writes are allowed for read-only formats, since they'll be stripped
	let support = file.format().tag_support(tag.tag_type());
	if support == TagSupport::Unsupported || (!support.is_writable() && !tag.is_empty()) {
		return Err(FileEncodingError::from(UnsupportedTagError).with_format(file.format()));
	}

	let format = file.format();
	<T as TagWriteExt>::save_to(tag, file, write_options).map_err(|e| e.with_format(format))
}

/// A reference to a concrete tag type (e.g., [`VorbisCommentsRef`] for [`VorbisComments`])
///
/// [`VorbisCommentsRef`]: crate::ogg::tag::VorbisCommentsRef
/// [`VorbisComments`]: crate::ogg::tag::VorbisComments
pub(crate) trait TagRef {
	type EncodingError: Into<TagEncodingError> + From<std::io::Error>;

	/// Attempt to write the tag to `file`
	fn write_to<F>(
		&mut self,
		file: VerifiedFile<'_, F>,
		write_options: WriteOptions,
	) -> std::result::Result<(), FileEncodingError>
	where
		F: FileLike;

	/// Attempt to encode the tag to a byte vec
	fn encode(
		&mut self,
		write_options: WriteOptions,
	) -> std::result::Result<Vec<u8>, Self::EncodingError>;

	/// Dump the tag to the given `writer`
	fn dump_to<W: std::io::Write>(
		&mut self,
		writer: &mut W,
		write_options: WriteOptions,
	) -> std::result::Result<(), TagEncodingError> {
		let bytes = self.encode(write_options).map_err(Into::into)?;
		writer
			.write_all(&bytes)
			.map_err(|e| Self::EncodingError::from(e).into())
	}
}

pub(crate) trait TagRefExt {
	/// Create a concrete tag reference from a [`Tag`] reference
	fn as_tag_ref(tag: &Tag) -> impl TagRef;
}

pub(crate) trait TagWriteExt {
	fn save_to<F>(
		&self,
		file: VerifiedFile<'_, F>,
		write_options: WriteOptions,
	) -> std::result::Result<(), FileEncodingError>
	where
		F: FileLike;
}

// https://rust-lang.github.io/api-guidelines/future-proofing.html#c-sealed
mod private {
	use crate::ape::ApeTag;
	use crate::id3::lyrics3::v1::Lyrics3Tag;
	use crate::id3::lyrics3::v2::Lyrics3v2Tag;
	use crate::id3::v1::Id3v1Tag;
	use crate::id3::v2::Id3v2Tag;
	use crate::iff::aiff::AiffTextChunks;
	use crate::iff::dff::DffTextChunks;
	use crate::iff::wav::RiffInfoList;
	use crate::mp4::Ilst;
	use crate::ogg::tag::VorbisComments;
	use crate::tag::Tag;

	pub trait Sealed {}

	impl Sealed for AiffTextChunks {}
	impl Sealed for ApeTag {}
	impl Sealed for DffTextChunks {}
	impl Sealed for Id3v1Tag {}
	impl Sealed for Id3v2Tag {}
	impl Sealed for Lyrics3Tag {}
	impl Sealed for Lyrics3v2Tag {}
	impl Sealed for Ilst {}
	impl Sealed for RiffInfoList {}
	impl Sealed for Tag {}
	impl Sealed for VorbisComments {}
}
