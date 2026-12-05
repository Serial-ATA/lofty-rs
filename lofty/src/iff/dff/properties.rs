use crate::config::ParsingMode;
use crate::iff::chunk::Chunk;
use crate::iff::dff::error::DffParseError;
use crate::properties::{ChannelMask, FileProperties};
use crate::util::math::RoundedDivision;

use std::borrow::Cow;
use std::io::{Read, Seek};
use std::time::Duration;

use byteorder::{BigEndian, ReadBytesExt};

/// The compression type used for the audio
///
/// This contains a non-exhaustive list of compression types
#[allow(non_camel_case_types)]
#[derive(Clone, Eq, PartialEq, Default, Debug)]
pub enum DffCompressionType {
	#[default]
	/// Uncompressed, plain DSD audio data
	None,
	/// DST Encoded audio data
	Dst,
	/// Catch-all for unknown compression algorithms
	Other {
		/// Identifier from the compression algorithm
		compression_type: [u8; 4],
		/// Human-readable description of the compression algorithm
		compression_name: String,
	},
}

impl DffCompressionType {
	/// Get the compression name for a compression type
	///
	/// For variants other than [`DffCompressionType::Other`], this will use statically known names.
	///
	/// # Examples
	///
	/// ```rust
	/// use lofty::iff::dff::DffCompressionType;
	///
	/// let compression_type = DffCompressionType::Dst;
	/// assert_eq!(compression_type.compression_name(), "DST Encoded");
	/// ```
	pub fn compression_name(&self) -> Cow<'_, str> {
		match self {
			DffCompressionType::None => Cow::Borrowed("not compressed"),
			DffCompressionType::Dst => Cow::Borrowed("DST Encoded"),
			DffCompressionType::Other {
				compression_name, ..
			} => Cow::from(compression_name),
		}
	}
}

/// A DFF file's audio properties
#[derive(Debug, Clone, PartialEq, Eq, Default)]
#[non_exhaustive]
pub struct DffProperties {
	pub(crate) duration: Duration,
	pub(crate) overall_bitrate: u32,
	pub(crate) audio_bitrate: u32,
	pub(crate) sample_rate: u32,
	pub(crate) sample_count: u64,
	pub(crate) channels: u16,
	pub(crate) channel_mask: Option<ChannelMask>,
	pub(crate) compression_type: DffCompressionType,
}

impl From<DffProperties> for FileProperties {
	fn from(input: DffProperties) -> Self {
		Self {
			duration: input.duration,
			overall_bitrate: Some(input.overall_bitrate),
			audio_bitrate: Some(input.audio_bitrate),
			sample_rate: Some(input.sample_rate),
			// This is a fixed value, so just verify that some other properties exist before setting it.
			// Just so we don't set it in the `read_properties = false` case
			bit_depth: (input.channels > 0).then_some(1),
			channels: u8::try_from(input.channels).ok(),
			channel_mask: input.channel_mask,
		}
	}
}

impl DffProperties {
	/// Duration of the audio
	pub fn duration(&self) -> Duration {
		self.duration
	}

	/// Overall bitrate (kbps)
	pub fn overall_bitrate(&self) -> u32 {
		self.overall_bitrate
	}

	/// Audio bitrate (kbps)
	pub fn audio_bitrate(&self) -> u32 {
		self.audio_bitrate
	}

	/// Sample rate (Hz)
	pub fn sample_rate(&self) -> u32 {
		self.sample_rate
	}

	/// Number of samples per channel
	pub fn sample_count(&self) -> u64 {
		self.sample_count
	}

	/// Channel count
	pub fn channels(&self) -> u16 {
		self.channels
	}

	/// Channel mask
	pub fn channel_mask(&self) -> Option<ChannelMask> {
		self.channel_mask
	}

	/// The compression algorithm used on the audio
	pub fn compression_type(&self) -> &DffCompressionType {
		&self.compression_type
	}
}

#[derive(Copy, Clone)]
pub(super) enum AudioDataInfo {
	Dsd {
		/// The "DSD " chunk size
		data_size: u64,
	},
	Dst {
		/// The cumulative "DSTF" chunk sizes
		data_size: u64,
		num_frames: u32,
	},
}

pub(super) fn read_properties(
	stream_len: u64,
	audio_data_info: AudioDataInfo,
	properties: &mut DffProperties,
) {
	let audio_data_size;
	match audio_data_info {
		AudioDataInfo::Dsd { data_size } => {
			audio_data_size = data_size;
			if properties.channels > 0 {
				properties.sample_count =
					data_size.saturating_mul(8) / u64::from(properties.channels);
			}
		},
		AudioDataInfo::Dst {
			data_size,
			num_frames,
		} => {
			audio_data_size = data_size;
			properties.sample_count = u64::from(num_frames)
				.saturating_mul(u64::from(properties.sample_rate))
				/ u64::from(DST_FIXED_FPS);
		},
	}

	if properties.sample_rate > 0 && properties.sample_count > 0 {
		let duration = properties
			.sample_count
			.saturating_mul(1000)
			.div_round(u64::from(properties.sample_rate));
		properties.duration = Duration::from_millis(duration);

		properties.overall_bitrate = stream_len
			.saturating_mul(8)
			.checked_div(duration)
			.unwrap_or(0) as u32;
		properties.audio_bitrate = (u128::from(audio_data_size)
			.saturating_mul(8)
			.saturating_mul(u128::from(properties.sample_rate))
			/ u128::from(properties.sample_count)
			/ 1000) as u32;
	}
}

pub(super) fn parse_prop_chunk<R>(
	mut chunk: Chunk<'_, R, BigEndian, u64>,
	properties: &mut DffProperties,
	parse_mode: ParsingMode,
) -> Result<(), DffParseError>
where
	R: Read + Seek,
{
	let mut prop_type = [0u8; 4];
	chunk.read_exact(&mut prop_type)?;

	if prop_type != *b"SND " {
		return Ok(()); // Just ignore it
	}

	let mut sub_chunks = chunk.sub_chunks();
	while let Some(mut sub_chunk) = sub_chunks.next(parse_mode)? {
		match &sub_chunk.fourcc {
			b"FS  " => {
				properties.sample_rate = sub_chunk.read_u32::<BigEndian>()?;
			},
			b"CHNL" => {
				properties.channels = sub_chunk.read_u16::<BigEndian>()?;
			},
			b"CMPR" => {
				let mut code = [0u8; 4];
				sub_chunk.read_exact(&mut code)?;

				properties.compression_type = match &code {
					b"DSD " => DffCompressionType::None,
					b"DST " => DffCompressionType::Dst,
					_ => {
						let count = sub_chunk.read_u8()?;
						let compression_name = sub_chunk.read_string(Some(u64::from(count)))?;

						DffCompressionType::Other {
							compression_type: code,
							compression_name,
						}
					},
				};
			},
			b"LSCO" => {
				let config = sub_chunk.read_u16::<BigEndian>()?;
				properties.channel_mask = ChannelMask::from_dff_loudspeaker_config(config);
			},
			_ => {},
		}
	}

	Ok(())
}

// https://sonicstudio.com/pdf/dsd/DSDIFF_1.5_Spec.pdf § 3.4.1
//
// "frameRate is the actual DST frame rate per second. The only valid value is 75."
const DST_FIXED_FPS: u16 = 75;

/// Parse the "DST " chunk
///
/// Returns the number of frames
pub(super) fn parse_dst_chunk<R>(
	mut chunk: Chunk<'_, R, BigEndian, u64>,
	parse_mode: ParsingMode,
) -> Result<AudioDataInfo, DffParseError>
where
	R: Read + Seek,
{
	let mut data_size = 0u64;
	let mut num_frames = None;

	let mut sub_chunks = chunk.sub_chunks();
	while let Some(mut sub_chunk) = sub_chunks.next(parse_mode)? {
		match &sub_chunk.fourcc {
			b"FRTE" => {
				let num_frames_val = sub_chunk.read_u32::<BigEndian>()?;

				let fps = sub_chunk.read_u16::<BigEndian>()?;
				if parse_mode == ParsingMode::Strict && fps != DST_FIXED_FPS {
					return Err(DffParseError::message("file contains invalid framerate"));
				}

				num_frames = Some(num_frames_val);
			},
			b"DSTF" => {
				data_size = data_size.saturating_add(sub_chunk.size());
			},
			_ => {},
		}
	}

	if num_frames.is_none() && parse_mode == ParsingMode::Strict {
		return Err(DffParseError::message("file does not specify a framerate"));
	}

	Ok(AudioDataInfo::Dst {
		data_size,
		num_frames: num_frames.unwrap_or(0),
	})
}
