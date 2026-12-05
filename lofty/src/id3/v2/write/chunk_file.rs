use crate::config::{ParseOptions, WriteOptions};
use crate::error::{
	FileEncodingError, FileParseError, SizeMismatchError, TooMuchDataError, UnknownFormatError,
};
use crate::file::FileType;
use crate::iff::chunk::{ChunkSize, Chunks};
use crate::iff::error::ChunkParseError;
use crate::io::{Length, Truncate, VerifiedFile};
use crate::util::io::FileLike;

use std::io::{Seek, SeekFrom, Write};
use std::ops::Range;

use byteorder::{ByteOrder, LittleEndian, WriteBytesExt};

const CHUNK_NAME_UPPER: [u8; 4] = *b"ID3 ";
const CHUNK_NAME_LOWER: [u8; 4] = *b"id3 ";
const JUNK_CHUNK_NAME: [u8; 4] = *b"JUNK";

fn handle_chunk_error(format: FileType, error: ChunkParseError) -> FileParseError {
	FileParseError::new(format, error.into())
}

fn write_id3v2_chunk<W, B, Size>(
	tag: &[u8],
	write_options: WriteOptions,
	writer: &mut W,
) -> Result<(), FileEncodingError>
where
	W: Write,
	B: ByteOrder,
	Size: ChunkSize,
{
	let Some(size) = u64::try_from(tag.len()).ok().and_then(Size::try_from_u64) else {
		return Err(TooMuchDataError.into());
	};

	if write_options.uppercase_id3v2_chunk {
		writer.write_all(&CHUNK_NAME_UPPER)?;
	} else {
		writer.write_all(&CHUNK_NAME_LOWER)?;
	}

	size.write::<_, B>(writer)?;
	writer.write_all(tag)?;

	// It is required an odd length chunk be padded with a 0
	// The 0 isn't included in the chunk size, however
	if !tag.len().is_multiple_of(2) {
		writer.write_u8(0)?;
	}

	Ok(())
}

pub(in crate::id3::v2) fn write_to_chunk_file<F, B, Size>(
	file: VerifiedFile<'_, F>,
	tag: &[u8],
	write_options: WriteOptions,
) -> Result<(), FileEncodingError>
where
	F: FileLike,
	B: ByteOrder,
	Size: ChunkSize,
{
	let Some(tag_chunk_size) = u64::try_from(tag.len()).ok().and_then(|len| {
		if len == 0 {
			// Stripping
			Some(0)
		} else {
			// Chunk header + content + padding (if needed)
			let pad = u64::from(!len.is_multiple_of(2));
			len.checked_add(Size::CHUNK_HEADER_LEN)?.checked_add(pad)
		}
	}) else {
		return Err(TooMuchDataError.into());
	};

	let format = file.format();
	let mut file = file.into_inner();

	// We only want to rely on the file size for the first chunk read.
	// Since a file can have trailing junk, but otherwise be valid, we actually want to use the
	// first chunk size, which (should) encompass the entire stream.
	let file_len = file.len()?;

	let file_context = find_existing_id3v2_tag::<_, B, Size>(
		&mut file,
		file_len,
		format,
		write_options.parse_options,
	)?;
	if let Some(existing_id3_tag) = file_context.existing_id3_tag.clone() {
		let existing_tag_len = existing_id3_tag.end - existing_id3_tag.start;

		// We can just overwrite tags at the end of the file
		if existing_id3_tag.end == file_context.stream_length
			&& file_len == file_context.stream_length
		{
			let Some(updated_stream_len) = file_context
				.stream_length
				.checked_sub(existing_tag_len)
				.and_then(|len| len.checked_add(tag_chunk_size))
			else {
				return Err(TooMuchDataError.into());
			};
			let Some(updated_chunk_size) =
				Size::try_from_u64(updated_stream_len - Size::CHUNK_HEADER_LEN)
			else {
				return Err(TooMuchDataError.into());
			};

			if tag.is_empty() {
				file.truncate(existing_id3_tag.start)?;
			} else {
				file.seek(SeekFrom::Start(existing_id3_tag.start))?;
				write_id3v2_chunk::<_, B, Size>(tag, write_options, &mut file)?;

				if existing_tag_len > tag_chunk_size {
					let remainder = existing_tag_len - tag_chunk_size;
					file.truncate(existing_id3_tag.end - remainder)?;
				}
			}

			// Update RIFF/FORM/FRM8 chunk size
			file.seek(SeekFrom::Start(4))?;
			updated_chunk_size.write::<_, B>(&mut file)?;

			return Ok(());
		}

		// WAV has a `JUNK` chunk we can use to avoid rewriting the whole file.
		// Unfortunately, AIFF doesn't have an equivalent, so we'll always have to rewrite.
		if format == FileType::Wav && write_options.preferred_padding.is_some() {
			if tag.is_empty() {
				log::debug!("No items to write, removing ID3v2 tag");

				file.seek(SeekFrom::Start(existing_id3_tag.start))?;
				file.write_all(&JUNK_CHUNK_NAME)?;

				// From the spec: "A JUNK chunk represents padding, filler or outdated information.
				// It contains no relevant data; it is a space filler of arbitrary size."
				//
				// So there's no need to overwrite the actual tag, we can just leave it in place with
				// the `JUNK` FourCC.
				return Ok(());
			}

			// - `CHUNK_HEADER_LEN`, since we need at least `CHUNK_HEADER_LEN` bytes to
			// write a `JUNK` chunk
			if (existing_tag_len - Size::CHUNK_HEADER_LEN) >= tag_chunk_size {
				let remainder = existing_tag_len - tag_chunk_size;
				let Some(junk_chunk_size) = Size::try_from_u64(remainder - Size::CHUNK_HEADER_LEN)
				else {
					return Err(TooMuchDataError.into());
				};

				log::trace!("Existing tag large enough to overwrite (padding size: {remainder})");

				file.seek(SeekFrom::Start(existing_id3_tag.start))?;
				write_id3v2_chunk::<_, B, Size>(tag, write_options, &mut file)?;

				file.write_all(&JUNK_CHUNK_NAME)?;
				junk_chunk_size.write::<_, B>(&mut file)?;
				return Ok(());
			}
		}

		log::debug!("Existing ID3v2 tag too small to overwrite, rewriting whole file");
	} else if tag.is_empty() {
		log::debug!("No tag to overwrite, nothing to do");
		return Ok(());
	}

	// If we can't overwrite the existing tag, just write the new one at the end of the stream and
	// strip out the old one. We have to rewrite the entire file anyway, might as well try to make
	// future writes cheaper.
	let mut insert_pos = file_context.stream_length;
	if let Some(existing_id3_tag) = file_context.existing_id3_tag.clone() {
		insert_pos -= existing_id3_tag.end - existing_id3_tag.start;
	}

	let Some(updated_chunk_size) =
		insert_pos
			.checked_add(tag_chunk_size)
			.and_then(|updated_stream_len| {
				Size::try_from_u64(updated_stream_len - Size::CHUNK_HEADER_LEN)
			})
	else {
		return Err(TooMuchDataError.into());
	};

	if let Some(existing_id3_tag) = file_context.existing_id3_tag {
		file.splice(existing_id3_tag, &[])?;
	}

	if !tag.is_empty() {
		let mut tag_bytes = Vec::with_capacity(tag_chunk_size as usize);
		write_id3v2_chunk::<_, B, Size>(tag, write_options, &mut tag_bytes)?;
		file.splice(insert_pos..insert_pos, &tag_bytes)?;
	}

	// Update RIFF/FORM/FRM8 chunk size
	file.seek(SeekFrom::Start(4))?;
	updated_chunk_size.write::<_, B>(&mut file)?;

	Ok(())
}

struct IffFileContext {
	stream_length: u64,
	existing_id3_tag: Option<Range<u64>>,
}

fn find_existing_id3v2_tag<F, B, Size>(
	file: &mut F,
	file_len: u64,
	format: FileType,
	parse_options: ParseOptions,
) -> Result<IffFileContext, FileParseError>
where
	F: FileLike,
	B: ByteOrder,
	Size: ChunkSize,
{
	let mut chunks = Chunks::<_, B, Size>::new(file, file_len);

	let Some(first_chunk) = chunks
		.next(parse_options.parsing_mode)
		.map_err(|e| handle_chunk_error(format, e))?
	else {
		return Err(UnknownFormatError.into());
	};

	let Some(actual_stream_size) = first_chunk.size().checked_add(Size::CHUNK_HEADER_LEN) else {
		return Err(SizeMismatchError.into());
	};

	if file_len < actual_stream_size {
		return Err(SizeMismatchError.into());
	}

	if file_len > actual_stream_size {
		log::warn!(
			"File size is larger than expected stream size ({file_len} bytes vs \
			 {actual_stream_size} bytes), there may be trailing junk data!"
		);
	}

	let mut context = IffFileContext {
		stream_length: actual_stream_size,
		existing_id3_tag: None,
	};

	let file = chunks.into_inner();

	// RIFF....WAVE / FORM....AIFF / FRM8........DSD
	let first_chunk_len = Size::CHUNK_HEADER_LEN + 4;
	file.seek(SeekFrom::Start(first_chunk_len))?;

	let mut chunks =
		Chunks::<_, B, Size>::new(file, context.stream_length.saturating_sub(first_chunk_len));
	while let Some(chunk) = chunks
		.next(parse_options.parsing_mode)
		.map_err(|e| handle_chunk_error(format, e))?
	{
		if chunk.fourcc == CHUNK_NAME_UPPER || chunk.fourcc == CHUNK_NAME_LOWER {
			// Need to add `first_chunk_len` since we started the chunk reader at that offset
			let chunk_start = chunk.start() + first_chunk_len;

			// Can't trust the written chunk size, since some encoders don't handle padding
			// correctly, see Chunks::skip(). Since skip detects invalid padding, we just let it
			// do the work and figure out where we are in the file afterwards.
			chunks.skip().map_err(|e| handle_chunk_error(format, e))?;

			let chunk_end = chunks.stream_position() + first_chunk_len;

			log::debug!(
				"Found existing ID3v2 chunk, size: {} bytes",
				chunk_end - chunk_start
			);
			context.existing_id3_tag = Some(chunk_start..chunk_end);
			break;
		}
	}

	Ok(context)
}

/// Write to an ID3v2 tag to a DSF file
///
/// DSF is technically a file consisting of chunks, but compared to [`write_to_chunk_file()`], the
/// tag is stored completely differently.
pub(in crate::id3::v2) fn write_to_dsf<F>(
	mut file: VerifiedFile<'_, F>,
	tag: &[u8],
) -> Result<(), FileEncodingError>
where
	F: FileLike,
{
	let header =
		crate::dsf::read::DsdChunk::read(&mut *file).map_err(Into::<FileParseError>::into)?;

	let new_total_file_size;
	let new_metadata_ptr;
	match header.metadata_ptr {
		Some(ptr) => {
			if ptr.get() > header.total_file_size {
				return Err(FileEncodingError::new(
					FileType::Dsf,
					String::from("existing metadata ptr is invalid").into(),
				));
			}

			if tag.is_empty() {
				// Drop the pointer and shrink the size
				new_total_file_size = ptr.get();
				new_metadata_ptr = 0;
			} else {
				new_total_file_size = ptr.get() + tag.len() as u64;
				new_metadata_ptr = ptr.get();
			}
		},
		None => {
			if tag.is_empty() {
				log::debug!("No tag to overwrite, nothing to do");
				return Ok(());
			}

			new_total_file_size = header.total_file_size + tag.len() as u64;
			new_metadata_ptr = header.total_file_size;
		},
	}

	file.seek(SeekFrom::Current(-16))?;
	file.write_u64::<LittleEndian>(new_total_file_size)?;
	file.write_u64::<LittleEndian>(new_metadata_ptr)?;

	if new_metadata_ptr == 0 {
		file.truncate(new_total_file_size)?;
		return Ok(());
	}

	file.splice(new_metadata_ptr.., &tag)?;

	Ok(())
}
