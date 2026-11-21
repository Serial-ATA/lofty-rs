pub(super) mod error;

use crate::config::{ParseOptions, WriteOptions, global_options};
use crate::error::{FileEncodingError, FileParseError, TagEncodingError, TooMuchDataError};
use crate::iff::chunk::{Chunks64, IFF_CHUNK_HEADER_64_BIT_SIZE};
use crate::iff::dff::error::DffParseError;
use crate::iff::dff::read::verify_dff;
use crate::iff::dff::tag::error::DffTextChunksEncodingError;
use crate::io::{FileLike, VerifiedFile};
use crate::tag::items::Timestamp;
use crate::tag::{
	Accessor, CompanionTag, ItemKey, ItemValue, MergeTag, SplitTag, Tag, TagExt, TagItem, TagRef,
	TagRefExt, TagType, TagWriteExt,
};
use crate::util::alloc::VecFallibleCapacity;

use std::borrow::Cow;
use std::io::Write;
use std::ops::Range;

use byteorder::{BigEndian, WriteBytesExt};
use lofty_attr::tag;

/// A reference type of a [`CommentType::SoundSource`]
#[allow(missing_docs)]
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum SoundSourceReference {
	DsdRecording,
	AnalogueRecording,
	PcmRecording,
	/// Some other reserved value
	Other(u16),
}

impl From<u16> for SoundSourceReference {
	fn from(value: u16) -> Self {
		match value {
			0 => SoundSourceReference::DsdRecording,
			1 => SoundSourceReference::AnalogueRecording,
			2 => SoundSourceReference::PcmRecording,
			_ => SoundSourceReference::Other(value),
		}
	}
}

impl From<SoundSourceReference> for u16 {
	fn from(value: SoundSourceReference) -> Self {
		match value {
			SoundSourceReference::DsdRecording => 0,
			SoundSourceReference::AnalogueRecording => 1,
			SoundSourceReference::PcmRecording => 2,
			SoundSourceReference::Other(value) => value,
		}
	}
}

/// A reference type of a [`CommentType::FileHistory`]
#[allow(missing_docs)]
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum FileHistoryReference {
	GeneralRemark,
	/// Name of the operator
	OperatorName,
	/// The name/type of the creating machine
	CreatingMachineName,
	TimeZoneInformation,
	/// Revision of the file
	FileRevision,
	/// Some other reserved value
	Other(u16),
}

impl From<u16> for FileHistoryReference {
	fn from(value: u16) -> Self {
		match value {
			0 => FileHistoryReference::GeneralRemark,
			1 => FileHistoryReference::OperatorName,
			2 => FileHistoryReference::CreatingMachineName,
			3 => FileHistoryReference::TimeZoneInformation,
			4 => FileHistoryReference::FileRevision,
			_ => FileHistoryReference::Other(value),
		}
	}
}

impl From<FileHistoryReference> for u16 {
	fn from(value: FileHistoryReference) -> Self {
		match value {
			FileHistoryReference::GeneralRemark => 0,
			FileHistoryReference::OperatorName => 1,
			FileHistoryReference::CreatingMachineName => 2,
			FileHistoryReference::TimeZoneInformation => 3,
			FileHistoryReference::FileRevision => 4,
			FileHistoryReference::Other(value) => value,
		}
	}
}

/// The type of a [`Comment`]
#[derive(Copy, Clone, Debug, PartialEq, Eq, Default)]
pub enum CommentType {
	/// A general comment about the file
	#[default]
	General,
	/// The comment is related to a specific channel number
	Channel(u16),
	/// The comment is related to the sound source
	SoundSource(SoundSourceReference),
	/// The comment is related to the file history
	FileHistory(FileHistoryReference),
	/// Some other reserved value
	Other {
		/// The raw comment type
		ty: u16,
		/// The raw reference
		reference: u16,
	},
}

/// Represents a DFF `COMT` chunk
#[derive(Default, Clone, Debug, PartialEq, Eq)]
pub struct Comment {
	/// The creation timestamp of the comment
	pub timestamp: Timestamp,
	/// The type of the comment
	pub ty: CommentType,
	/// The comment's text
	pub text: String,
}

/// ## Item storage
///
/// `DFF` has a few chunks for storing basic metadata, all of
/// which can only appear once in a file, except for comments.
///
/// ## Conversions
///
/// ### To `Tag`
///
/// The fields map to the following [`ItemKey`]s:
///
/// * `artist` -> [`ItemKey::TrackArtist`]
/// * `title` -> [`ItemKey::TrackTitle`]
///
/// Comments cannot be converted.
///
/// ### From `Tag`
///
/// All of the [`ItemKey`]s referenced in the conversion to [`Tag`] will be checked.
#[derive(Default, Clone, Debug, PartialEq, Eq)]
#[tag(
	description = "`DFF` text chunks",
	tag_type = DffText,
	supported_formats(Dff)
)]
pub struct DffTextChunks {
	/// The name of the artist
	pub artist: Option<String>,
	/// The title of the project in the file
	pub title: Option<String>,
	/// Comments about the file
	pub comments: Vec<Comment>,
}

impl Accessor for DffTextChunks {
	fn artist(&self) -> Option<Cow<'_, str>> {
		self.artist.as_deref().map(Cow::Borrowed)
	}
	fn set_artist(&mut self, value: String) {
		self.artist = Some(value)
	}
	fn remove_artist(&mut self) {
		self.artist = None
	}

	fn title(&self) -> Option<Cow<'_, str>> {
		self.title.as_deref().map(Cow::Borrowed)
	}
	fn set_title(&mut self, value: String) {
		self.title = Some(value)
	}
	fn remove_title(&mut self) {
		self.title = None
	}
}

impl DffTextChunks {
	/// Create a new empty `DffTextChunks`
	///
	/// # Examples
	///
	/// ```rust
	/// use lofty::iff::dff::DffTextChunks;
	/// use lofty::tag::TagExt;
	///
	/// let tag = DffTextChunks::new();
	/// assert!(tag.is_empty());
	/// ```
	pub fn new() -> Self {
		Self::default()
	}
}

impl TagExt for DffTextChunks {
	type RefKey<'a> = &'a ItemKey;

	#[inline]
	fn tag_type(&self) -> TagType {
		TagType::DffText
	}

	fn len(&self) -> usize {
		usize::from(self.title.is_some()) + usize::from(self.artist.is_some()) + self.comments.len()
	}

	fn contains<'a>(&'a self, key: Self::RefKey<'a>) -> bool {
		match key {
			ItemKey::TrackTitle => self.title.is_some(),
			ItemKey::TrackArtist => self.artist.is_some(),
			_ => false,
		}
	}

	fn is_empty(&self) -> bool {
		let DffTextChunks {
			artist,
			title,
			comments,
		} = self;

		artist.is_none() && title.is_none() && comments.is_empty()
	}

	fn dump_to<W: Write>(
		&self,
		writer: &mut W,
		write_options: WriteOptions,
	) -> std::result::Result<(), TagEncodingError> {
		DffTextChunksRef {
			artist: self.artist.as_deref(),
			title: self.title.as_deref(),
			comments: self.comments.as_slice(),
		}
		.dump_to(writer, write_options)
	}

	fn clear(&mut self) {
		*self = Self::default();
	}
}

impl TagWriteExt for DffTextChunks {
	fn save_to<F>(
		&self,
		file: VerifiedFile<'_, F>,
		write_options: WriteOptions,
	) -> std::result::Result<(), FileEncodingError>
	where
		F: FileLike,
	{
		DffTextChunksRef {
			artist: self.artist.as_deref(),
			title: self.title.as_deref(),
			comments: self.comments.as_slice(),
		}
		.write_to(file, write_options)
	}
}

#[derive(Debug, Clone, Default)]
pub struct SplitTagRemainder(DffTextChunks);

impl SplitTag for DffTextChunks {
	type Remainder = SplitTagRemainder;

	fn split_tag(mut self) -> (Self::Remainder, Tag) {
		let mut tag = Tag::new(TagType::DffText);

		let push_item = |field: &mut Option<String>, item_key: ItemKey, tag: &mut Tag| {
			if let Some(text) = field.take() {
				tag.items
					.push(TagItem::new(item_key, ItemValue::Text(text)))
			}
		};

		push_item(&mut self.title, ItemKey::TrackTitle, &mut tag);
		push_item(&mut self.artist, ItemKey::TrackArtist, &mut tag);

		(SplitTagRemainder(self), tag)
	}
}

impl MergeTag for SplitTagRemainder {
	type Merged = DffTextChunks;

	fn merge_tag(self, mut tag: Tag) -> Self::Merged {
		let SplitTagRemainder(mut merged) = self;

		merged.title = merged
			.title
			.or_else(|| tag.take_strings(ItemKey::TrackTitle).next());
		merged.artist = merged
			.artist
			.or_else(|| tag.take_strings(ItemKey::TrackArtist).next());

		merged
	}
}

impl From<DffTextChunks> for Tag {
	fn from(input: DffTextChunks) -> Self {
		let (remainder, mut tag) = input.split_tag();

		if unsafe { global_options().preserve_format_specific_items } && !remainder.0.is_empty() {
			tag.companion_tag = Some(CompanionTag::DffText(remainder.0));
		}

		tag
	}
}

impl From<Tag> for DffTextChunks {
	fn from(mut input: Tag) -> Self {
		if unsafe { global_options().preserve_format_specific_items }
			&& let Some(companion) = input.companion_tag.take().and_then(CompanionTag::dff_text)
		{
			return SplitTagRemainder(companion).merge_tag(input);
		}

		SplitTagRemainder::default().merge_tag(input)
	}
}

impl TagRefExt for DffTextChunks {
	fn as_tag_ref(tag: &Tag) -> impl TagRef {
		DffTextChunksRef {
			artist: tag.get_string(ItemKey::TrackArtist),
			title: tag.get_string(ItemKey::TrackTitle),
			comments: tag
				.companion_tag
				.as_ref()
				.and_then(CompanionTag::dff_text_ref)
				.map_or(&[], |tag| tag.comments.as_slice()),
		}
	}
}

pub(crate) struct DffTextChunksRef<'a> {
	pub artist: Option<&'a str>,
	pub title: Option<&'a str>,
	pub comments: &'a [Comment],
}

impl TagRef for DffTextChunksRef<'_> {
	type EncodingError = DffTextChunksEncodingError;

	fn write_to<F>(
		&mut self,
		file: VerifiedFile<'_, F>,
		write_options: WriteOptions,
	) -> Result<(), FileEncodingError>
	where
		F: FileLike,
	{
		let mut file = file.into_inner();
		let existing_chunks = find_existing_chunks(&mut file, write_options.parse_options)
			.map_err(FileParseError::from)?;
		self.write_to_inner(&mut file, existing_chunks, write_options)
	}

	fn encode(&mut self, _write_options: WriteOptions) -> Result<Vec<u8>, Self::EncodingError> {
		let mut encoded = self.encode_comt()?;
		let master_info_items = self.encode_master_info_items()?;
		if !master_info_items.is_empty() {
			let master_info_len = master_info_items.len() as u64;
			encoded.extend(b"DIIN");
			encoded.extend(master_info_len.to_be_bytes());
			encoded.extend(master_info_items);
		}
		Ok(encoded)
	}
}

impl DffTextChunksRef<'_> {
	fn encode_comt(&self) -> Result<Vec<u8>, DffTextChunksEncodingError> {
		if self.comments.is_empty() {
			return Ok(Vec::new());
		}

		let Ok(num_comments) = u16::try_from(self.comments.len()) else {
			return Err(TooMuchDataError.into());
		};

		let mut comt_chunk = Vec::new();
		comt_chunk.write_all(b"COMT")?;
		// Placeholder for 64-bit chunk size
		comt_chunk.write_all(&[0; 8])?;
		comt_chunk.write_u16::<BigEndian>(num_comments)?;

		for comment in self.comments {
			comt_chunk.write_u16::<BigEndian>(comment.timestamp.year)?;
			comt_chunk.write_u8(comment.timestamp.month.unwrap_or(0))?;
			comt_chunk.write_u8(comment.timestamp.day.unwrap_or(0))?;
			comt_chunk.write_u8(comment.timestamp.hour.unwrap_or(0))?;
			comt_chunk.write_u8(comment.timestamp.minute.unwrap_or(0))?;

			let (ty, reference) = match comment.ty {
				CommentType::General => (0, 0),
				CommentType::Channel(reference) => (1, reference),
				CommentType::SoundSource(reference) => (2, reference.into()),
				CommentType::FileHistory(reference) => (3, reference.into()),
				CommentType::Other { ty, reference } => (ty, reference),
			};

			comt_chunk.write_u16::<BigEndian>(ty)?;
			comt_chunk.write_u16::<BigEndian>(reference)?;

			let Ok(count) = u32::try_from(comment.text.len()) else {
				return Err(TooMuchDataError.into());
			};

			comt_chunk.write_u32::<BigEndian>(count)?;
			comt_chunk.write_all(comment.text.as_bytes())?;

			if count % 2 != 0 {
				comt_chunk.write_u8(0)?;
			}
		}

		let payload_size = (comt_chunk.len() - IFF_CHUNK_HEADER_64_BIT_SIZE as usize) as u64;
		comt_chunk[4..12].copy_from_slice(&payload_size.to_be_bytes());

		Ok(comt_chunk)
	}

	fn encode_master_info_items(&self) -> Result<Vec<u8>, DffTextChunksEncodingError> {
		fn write_string_chunk(
			id: [u8; 4],
			value: &str,
			writer: &mut Vec<u8>,
		) -> Result<(), DffTextChunksEncodingError> {
			let Ok(count) = u32::try_from(value.len()) else {
				return Err(TooMuchDataError.into());
			};

			// 4-byte count + string bytes (excluding odd-length pad byte)
			let chunk_size = u64::from(count) + 4;
			writer.extend(id);
			writer.extend(chunk_size.to_be_bytes());
			writer.extend(count.to_be_bytes());
			writer.extend(value.as_bytes());
			if !value.len().is_multiple_of(2) {
				writer.push(0);
			}

			Ok(())
		}

		let mut master_info_chunks = Vec::new();
		if let Some(artist) = self.artist {
			write_string_chunk(*b"DIAR", artist, &mut master_info_chunks)?;
		}
		if let Some(title) = self.title {
			write_string_chunk(*b"DITI", title, &mut master_info_chunks)?;
		}

		Ok(master_info_chunks)
	}

	fn write_to_inner<F>(
		&mut self,
		file: &mut F,
		mut existing_chunks: ExistingChunks,
		_write_options: WriteOptions,
	) -> Result<(), FileEncodingError>
	where
		F: FileLike,
	{
		let comt_chunk = self.encode_comt().map_err(TagEncodingError::from)?;
		let master_info_chunks = self
			.encode_master_info_items()
			.map_err(TagEncodingError::from)?;

		let mut bytes_removed = 0u64;
		let mut bytes_added = 0u64;

		existing_chunks
			.ranges
			.sort_unstable_by_key(|range| range.start);
		for range in existing_chunks.ranges.into_iter().rev() {
			let len = range.end - range.start;
			bytes_removed += len;

			if range.end <= existing_chunks.audio_data_end {
				existing_chunks.audio_data_end -= len;
			}

			for diin in &mut existing_chunks.master_info_chunks {
				if range.end <= diin.range.start {
					diin.range.start -= len;
					diin.range.end -= len;
				} else if range.start >= diin.range.start && range.end <= diin.range.end {
					diin.range.end -= len;
					diin.len = diin.len.saturating_sub(len);
				}
			}

			file.splice(range, &[])?;
		}

		let has_existing_diin = !existing_chunks.master_info_chunks.is_empty();

		// Complex, less fun case: updating existing DIIN chunks
		for (idx, diin) in existing_chunks
			.master_info_chunks
			.into_iter()
			.enumerate()
			.rev()
		{
			let items_to_insert = if idx == 0 {
				// Only going to update the first DIIN
				master_info_chunks.as_slice()
			} else {
				&[]
			};

			if diin.len == 0 && items_to_insert.is_empty() {
				let len = diin.range.end - diin.range.start;
				bytes_removed += len;

				if diin.range.end <= existing_chunks.audio_data_end {
					existing_chunks.audio_data_end -= len;
				}

				log::warn!("discarding duplicate DIIN chunk");

				file.splice(diin.range, &[])?;
				continue;
			}

			let new_master_info_len = diin.len + items_to_insert.len() as u64;
			let needs_pad = !new_master_info_len.is_multiple_of(2);

			// Update the padding (if necessary)
			if diin.padded && !needs_pad {
				// Strip the existing padding

				let pad_start = diin.range.end - 1;
				file.splice(pad_start..diin.range.end, &[])?;
				bytes_removed += 1;

				if diin.range.end <= existing_chunks.audio_data_end {
					existing_chunks.audio_data_end -= 1;
				}
			} else if !diin.padded && needs_pad {
				// Add new padding

				file.splice(diin.range.end..diin.range.end, &[0])?;
				bytes_added += 1;

				if diin.range.end <= existing_chunks.audio_data_end {
					existing_chunks.audio_data_end += 1;
				}
			}

			if !items_to_insert.is_empty() {
				let diin_payload_start = diin.range.start + u64::from(IFF_CHUNK_HEADER_64_BIT_SIZE);
				file.splice(diin_payload_start..diin_payload_start, &items_to_insert)?;
				bytes_added += items_to_insert.len() as u64;

				if diin_payload_start <= existing_chunks.audio_data_end {
					existing_chunks.audio_data_end += items_to_insert.len() as u64;
				}
			}

			file.splice(
				diin.range.start + 4..diin.range.start + u64::from(IFF_CHUNK_HEADER_64_BIT_SIZE),
				&new_master_info_len.to_be_bytes(),
			)?;
		}

		// Fun case: getting to write the DIIN chunk ourselves
		if !has_existing_diin && !master_info_chunks.is_empty() {
			let master_info_len = master_info_chunks.len() as u64;
			let mut diin_chunk = Vec::try_with_capacity_stable(
				master_info_chunks.len() + IFF_CHUNK_HEADER_64_BIT_SIZE as usize,
			)?;
			diin_chunk.extend(b"DIIN");
			diin_chunk.extend(master_info_len.to_be_bytes());
			diin_chunk.extend(&master_info_chunks);

			bytes_added += diin_chunk.len() as u64;
			file.splice(
				existing_chunks.audio_data_end..existing_chunks.audio_data_end,
				&diin_chunk,
			)?;
		}

		if !comt_chunk.is_empty() {
			bytes_added += comt_chunk.len() as u64;
			file.splice(
				existing_chunks.audio_data_end..existing_chunks.audio_data_end,
				&comt_chunk,
			)?;
		}

		let Some(new_stream_len) = existing_chunks
			.stream_len
			.saturating_sub(bytes_removed)
			.checked_add(bytes_added)
		else {
			return Err(TooMuchDataError.into());
		};
		file.splice(
			4..u64::from(IFF_CHUNK_HEADER_64_BIT_SIZE),
			&new_stream_len.to_be_bytes(),
		)?;

		Ok(())
	}
}

// FRM8........DSD
const FIRST_CHUNK_LEN: u64 = (IFF_CHUNK_HEADER_64_BIT_SIZE as u64) + 4;

struct MasterInfoChunk {
	range: Range<u64>,
	/// Length of the chunk *content*
	len: u64,
	/// Whether the chunk has a padding byte
	padded: bool,
}

#[derive(Default)]
struct ExistingChunks {
	stream_len: u64,
	ranges: Vec<Range<u64>>,
	audio_data_end: u64,
	// Realistically, a file should only have 1 DIIN chunk. but we'll play it safe...
	master_info_chunks: Vec<MasterInfoChunk>,
}

fn find_existing_chunks<F>(
	file: &mut F,
	parse_options: ParseOptions,
) -> Result<ExistingChunks, DffParseError>
where
	F: FileLike,
{
	let mut existing_chunks = ExistingChunks::default();
	existing_chunks.stream_len = verify_dff(file)?;

	let file_len = file.len()?.saturating_sub(FIRST_CHUNK_LEN);
	let chunks_len = existing_chunks.stream_len.saturating_sub(4).min(file_len);

	let mut found_audio_data = false;

	let mut chunks = Chunks64::<_, BigEndian>::new(file, chunks_len);
	while let Some(mut chunk) = chunks.next(parse_options.parsing_mode)? {
		match &chunk.fourcc {
			b"COMT" => {
				let start = FIRST_CHUNK_LEN + chunk.start();

				// Can't trust the written chunk size, since some encoders don't handle padding
				// correctly, see Chunks::skip(). Since skip detects invalid padding, we just let it
				// do the work and figure out where we are in the file afterwards.
				chunks.skip()?;

				existing_chunks
					.ranges
					.push(start..FIRST_CHUNK_LEN + chunks.stream_position());
			},
			b"DIIN" => {
				let diin_start = FIRST_CHUNK_LEN + chunk.start();
				let diin_payload_start = diin_start + u64::from(IFF_CHUNK_HEADER_64_BIT_SIZE);
				let len = chunk.size();

				{
					let mut sub_chunks = chunk.sub_chunks();
					while let Some(sub_chunk) = sub_chunks.next(parse_options.parsing_mode)? {
						if sub_chunk.fourcc == *b"DIAR" || sub_chunk.fourcc == *b"DITI" {
							let start = diin_payload_start + sub_chunk.start();

							sub_chunks.skip()?;
							existing_chunks
								.ranges
								.push(start..diin_payload_start + sub_chunks.stream_position());
						}
					}
				}

				chunks.skip()?;

				let diin_end = FIRST_CHUNK_LEN + chunks.stream_position();
				let unpadded_end = diin_payload_start + len;
				let has_pad = diin_end > unpadded_end;

				existing_chunks.master_info_chunks.push(MasterInfoChunk {
					range: diin_start..diin_end,
					len,
					padded: has_pad,
				});
			},
			b"DSD " | b"DST " => {
				found_audio_data = true;
				chunks.skip()?;
				existing_chunks.audio_data_end = FIRST_CHUNK_LEN + chunks.stream_position();
			},
			_ => {},
		}
	}

	if !found_audio_data {
		return Err(DffParseError::message(
			"file doesn't contain any audio data",
		));
	}

	Ok(existing_chunks)
}
