use crate::config::{ParseOptions, ParsingMode};
use crate::error::{TagParseError, UnknownFormatError};
use crate::id3::v2::Id3v2Tag;
use crate::iff::chunk::{Chunk, Chunks64};
use crate::iff::dff::error::DffParseError;
use crate::iff::dff::properties::{
	AudioDataInfo, parse_dst_chunk, parse_prop_chunk, read_properties,
};
use crate::iff::dff::tag::error::DffTextChunksParseError;
use crate::iff::dff::{
	Comment, CommentType, DffFile, DffProperties, DffTextChunks, FileHistoryReference,
	SoundSourceReference,
};
use crate::tag::TagExt;
use crate::tag::items::Timestamp;
use crate::util::io::SeekStreamLen;

use std::io::{Read, Seek};

use byteorder::{BigEndian, ReadBytesExt};

// Verifies that the stream is a DFF file and returns the stream length
pub(crate) fn verify_dff<T>(reader: &mut T) -> Result<u64, DffParseError>
where
	T: Read + Seek,
{
	let mut id = [0; 16];
	reader.read_exact(&mut id)?;

	if &id[..4] != b"FRM8" || &id[12..] != b"DSD " {
		return Err(UnknownFormatError.into());
	}

	log::debug!("File verified to be DFF");
	Ok(u64::from_be_bytes(id[4..12].try_into().unwrap()))
}

pub(super) fn read_from<R>(
	reader: &mut R,
	parse_options: ParseOptions,
) -> Result<DffFile, DffParseError>
where
	R: Read + Seek,
{
	let stream_len = verify_dff(reader)?;

	// - 16 for the FRM8 chunk we already read
	let file_len = reader.stream_len_hack()?.saturating_sub(16);

	let mut text_chunks = DffTextChunks::default();
	let mut id3v2_tag: Option<Id3v2Tag> = None;
	let mut properties = DffProperties::default();
	let mut audio_data_info = None;

	let mut chunks = Chunks64::<_, BigEndian>::new(reader, file_len);
	while let Some(mut chunk) = chunks.next(parse_options.parsing_mode)? {
		match &chunk.fourcc {
			// Property chunks
			b"PROP" if parse_options.read_properties => {
				parse_prop_chunk(chunk, &mut properties, parse_options.parsing_mode)?;
			},
			b"DSD " if parse_options.read_properties => {
				audio_data_info = Some(AudioDataInfo::Dsd {
					data_size: chunk.size(),
				});
			},
			b"DST " if parse_options.read_properties => {
				audio_data_info = Some(parse_dst_chunk(chunk, parse_options.parsing_mode)?);
			},

			// Tag chunks
			b"ID3 " | b"id3 " if parse_options.read_tags => {
				let Some(tag) = chunk
					.id3_chunk(parse_options)
					.map_err(TagParseError::from)?
				else {
					continue;
				};
				if let Some(existing_tag) = id3v2_tag.as_mut() {
					log::warn!("Duplicate ID3v2 tag found, appending frames to previous tag");

					// https://github.com/Serial-ATA/lofty-rs/issues/87
					// Duplicate tags should have their frames appended to the previous
					for frame in tag.frames {
						existing_tag.insert(frame);
					}
					continue;
				}
				id3v2_tag = Some(tag);
			},

			// These chunks are expected to appear at most once per file,
			// so there's no need to replace anything we already read
			b"COMT" if parse_options.read_tags && text_chunks.comments.is_empty() => {
				parse_comments(&mut chunk, &mut text_chunks.comments, parse_options)
					.map_err(TagParseError::from)?;
			},
			b"DIIN"
				if parse_options.read_tags
					&& (text_chunks.artist.is_none() || text_chunks.title.is_none()) =>
			{
				parse_master_info(&mut text_chunks, chunk, parse_options.parsing_mode)
					.map_err(TagParseError::from)?;
			},
			_ => {},
		}
	}

	if parse_options.read_properties {
		let Some(audio_data_info) = audio_data_info else {
			return Err(DffParseError::message("file contains no sound data"));
		};

		read_properties(stream_len, audio_data_info, &mut properties);
	}

	Ok(DffFile {
		text_chunks_tag: (!text_chunks.is_empty()).then_some(text_chunks),
		id3v2_tag,
		properties,
	})
}

/// Parse a `COMT` chunk
fn parse_comments<R>(
	chunk: &mut Chunk<'_, R, BigEndian, u64>,
	comments: &mut Vec<Comment>,
	parse_options: ParseOptions,
) -> Result<(), DffTextChunksParseError>
where
	R: Read + Seek,
{
	let num_comments = chunk.read_u16::<BigEndian>()?;

	for i in 0..num_comments {
		let year = chunk.read_u16::<BigEndian>()?;
		let month = chunk.read_u8()?;
		let day = chunk.read_u8()?;
		let hour = chunk.read_u8()?;
		let minutes = chunk.read_u8()?;

		let timestamp = Timestamp {
			year,
			month: if month > 0 { Some(month) } else { None },
			day: if day > 0 { Some(day) } else { None },
			hour: Some(hour),
			minute: Some(minutes),
			second: None,
		};

		let ty = chunk.read_u16::<BigEndian>()?;
		let reference = chunk.read_u16::<BigEndian>()?;

		let ty = match ty {
			0 => CommentType::General,
			1 => CommentType::Channel(reference),
			2 => CommentType::SoundSource(SoundSourceReference::from(reference)),
			3 => CommentType::FileHistory(FileHistoryReference::from(reference)),
			_ => CommentType::Other { ty, reference },
		};

		let count = chunk.read_u32::<BigEndian>()?;
		let text = chunk.read_string(Some(u64::from(count)))?;

		comments.push(Comment {
			timestamp,
			ty,
			text,
		});

		// Odd-sized comments are padded with a 0, which is NOT included in the size.
		//
		// The padding of the final comment is left for `Chunks::skip()`, since it
		// may not have been written.
		if count % 2 != 0 && i + 1 < num_comments {
			let pad = chunk.read_u8()?;
			if pad != 0 {
				if parse_options.parsing_mode == ParsingMode::Strict {
					return Err(DffTextChunksParseError::message(
						"`COMT` chunk has invalid padding",
					));
				}

				// Just give up on the rest of the comments and continue on
				log::warn!(
					"`COMT` chunk has invalid padding, skipping {} bytes of remaining comments",
					chunk.remaining_size()
				);
				return Ok(());
			}
		}
	}

	Ok(())
}

/// Parse a `DIIN` chunk
fn parse_master_info<R>(
	text_chunks: &mut DffTextChunks,
	mut chunk: Chunk<'_, R, BigEndian, u64>,
	parse_mode: ParsingMode,
) -> Result<(), DffTextChunksParseError>
where
	R: Read + Seek,
{
	let mut sub_chunks = chunk.sub_chunks();
	while let Some(mut chunk) = sub_chunks.next(parse_mode)? {
		match &chunk.fourcc {
			b"DIAR" if text_chunks.artist.is_none() => {
				let count = chunk.read_u32::<BigEndian>()?;
				text_chunks.artist = Some(chunk.read_string(Some(u64::from(count)))?)
			},
			b"DITI" if text_chunks.title.is_none() => {
				let count = chunk.read_u32::<BigEndian>()?;
				text_chunks.title = Some(chunk.read_string(Some(u64::from(count)))?)
			},
			_ => {},
		}
	}

	Ok(())
}
