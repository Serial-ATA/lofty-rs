use super::atom_info::{AtomIdent, AtomInfo};
use super::read::{AtomReader, find_child_atom, skip_atom};
use crate::config::ParsingMode;
use crate::error::NotEnoughDataError;
use crate::macros::try_vec;
use crate::mp4::error::{AtomParseError, Mp4ParseError};
use crate::properties::FileProperties;
use crate::util::alloc::VecFallibleCapacity;
use crate::util::math::RoundedDivision;

use std::io::{Cursor, Read, Seek, SeekFrom};
use std::time::Duration;

use byteorder::{BigEndian, ReadBytesExt};

/// An MP4 file's audio codec
#[derive(Debug, Copy, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum Mp4Codec {
	/// Advanced Audio Coding
	AAC,
	/// Apple Lossless Audio Codec
	ALAC,
	/// MPEG Audio Layer 3
	MP3,
	/// Free Lossless Audio Codec
	FLAC,
}

/// MPEG-4 Audio Object Type as defined in ISO 14496-3
#[derive(Default, Debug, Copy, Clone, PartialEq, Eq)]
#[rustfmt::skip]
#[non_exhaustive]
pub enum AudioObjectType {
	// https://en.wikipedia.org/wiki/MPEG-4_Part_3#MPEG-4_Audio_Object_Types

	/// Null/unknown object type
	#[default]
	NULL = 0,
	/// AAC Main Profile
	AacMain = 1,
	/// AAC Low Complexity
	AacLowComplexity = 2,
	/// AAC Scalable Sample Rate
	AacScalableSampleRate = 3,
	/// AAC Long Term Predictor
	AacLongTermPrediction = 4,
	/// Spectral Band Replication
	SpectralBandReplication = 5,
	/// AAC Scalable
	AACScalable = 6,
	/// Twin VQ
	TwinVQ = 7,
	/// Code Excited Linear Prediction (CELP)
	CodeExcitedLinearPrediction = 8,
	/// Harmonic Vector Excitation Coding (HVXC)
	HarmonicVectorExcitationCoding = 9,
	/// Text-To-Speech Interface (TTSI)
	TextToSpeechtInterface = 12,
	/// Main Synthetic
	MainSynthetic = 13,
	/// Wavetable Synthesis
	WavetableSynthesis = 14,
	/// General MIDI
	GeneralMIDI = 15,
	/// Algorithmic Synthesis and Audio FX
	AlgorithmicSynthesis = 16,
	/// Error Resilient AAC Low Complexity
	ErrorResilientAacLowComplexity = 17,
	/// Error Resilient AAC Long Term Prediction
	ErrorResilientAacLongTermPrediction = 19,
	/// Error Resilient AAC Scalable
	ErrorResilientAacScalable = 20,
	/// Error Resilient AAC TwinVQ
	ErrorResilientAacTwinVQ = 21,
	/// Error Resilient Bit Sliced Arithmetic Coding
	ErrorResilientAacBitSlicedArithmeticCoding = 22,
	/// Error Resilient AAC Low Delay
	ErrorResilientAacLowDelay = 23,
	/// Error Resilient Code Excited Linear Prediction
	ErrorResilientCodeExcitedLinearPrediction = 24,
	/// Error Resilient Harmonic Vector Excitation Coding
	ErrorResilientHarmonicVectorExcitationCoding = 25,
	/// Error Resilient Harmonic and Individual Lines plus Noise
	ErrorResilientHarmonicIndividualLinesNoise = 26,
	/// Error Resilient Parametric
	ErrorResilientParametric = 27,
	/// Sinusoidal Coding (SSC)
	SinuSoidalCoding = 28,
	/// Parametric Stereo
	ParametricStereo = 29,
	/// MPEG Surround
	MpegSurround = 30,
	/// MPEG Layer 1
	MpegLayer1 = 32,
	/// MPEG Layer 2
	MpegLayer2 = 33,
	/// MPEG Layer 3
	MpegLayer3 = 34,
	/// Direct Stream Transfer (DST)
	DirectStreamTransfer = 35,
	/// Audio Lossless Coding (ALS)
	AudioLosslessCoding = 36,
	/// Scalable Lossless Coding (SLS)
	ScalableLosslessCoding = 37,
	/// Scalable Lossless Coding non-core
	ScalableLosslessCodingNoneCore = 38,
	/// Error Resilient AAC Enhanced Low Delay
	ErrorResilientAacEnhancedLowDelay = 39,
	/// Symbolic Music Representation Simple
	SymbolicMusicRepresentationSimple = 40,
	/// Symbolic Music Representation Main
	SymbolicMusicRepresentationMain = 41,
	/// Unified Speech and Audio Coding (USAC)
	UnifiedSpeechAudioCoding = 42,
	/// Spatial Audio Object Coding (SAOC)
	SpatialAudioObjectCoding = 43,
	/// Low Delay MPEG Surround
	LowDelayMpegSurround = 44,
	/// Spatial Audio Object Coding - Dialogue Enhancement
	SpatialAudioObjectCodingDialogueEnhancement = 45,
	/// Audio Sync
	AudioSync = 46,
}

impl TryFrom<u8> for AudioObjectType {
	type Error = ();

	#[rustfmt::skip]
	fn try_from(value: u8) -> std::result::Result<Self, Self::Error> {
		match value {
			1  => Ok(Self::AacMain),
			2  => Ok(Self::AacLowComplexity),
			3  => Ok(Self::AacScalableSampleRate),
			4  => Ok(Self::AacLongTermPrediction),
			5  => Ok(Self::SpectralBandReplication),
			6  => Ok(Self::AACScalable),
			7  => Ok(Self::TwinVQ),
			8  => Ok(Self::CodeExcitedLinearPrediction),
			9  => Ok(Self::HarmonicVectorExcitationCoding),
			12 => Ok(Self::TextToSpeechtInterface),
			13 => Ok(Self::MainSynthetic),
			14 => Ok(Self::WavetableSynthesis),
			15 => Ok(Self::GeneralMIDI),
			16 => Ok(Self::AlgorithmicSynthesis),
			17 => Ok(Self::ErrorResilientAacLowComplexity),
			19 => Ok(Self::ErrorResilientAacLongTermPrediction),
			20 => Ok(Self::ErrorResilientAacScalable),
			21 => Ok(Self::ErrorResilientAacTwinVQ),
			22 => Ok(Self::ErrorResilientAacBitSlicedArithmeticCoding),
			23 => Ok(Self::ErrorResilientAacLowDelay),
			24 => Ok(Self::ErrorResilientCodeExcitedLinearPrediction),
			25 => Ok(Self::ErrorResilientHarmonicVectorExcitationCoding),
			26 => Ok(Self::ErrorResilientHarmonicIndividualLinesNoise),
			27 => Ok(Self::ErrorResilientParametric),
			28 => Ok(Self::SinuSoidalCoding),
			29 => Ok(Self::ParametricStereo),
			30 => Ok(Self::MpegSurround),
			32 => Ok(Self::MpegLayer1),
			33 => Ok(Self::MpegLayer2),
			34 => Ok(Self::MpegLayer3),
			35 => Ok(Self::DirectStreamTransfer),
			36 => Ok(Self::AudioLosslessCoding),
			37 => Ok(Self::ScalableLosslessCoding),
			38 => Ok(Self::ScalableLosslessCodingNoneCore),
			39 => Ok(Self::ErrorResilientAacEnhancedLowDelay),
			40 => Ok(Self::SymbolicMusicRepresentationSimple),
			41 => Ok(Self::SymbolicMusicRepresentationMain),
			42 => Ok(Self::UnifiedSpeechAudioCoding),
			43 => Ok(Self::SpatialAudioObjectCoding),
			44 => Ok(Self::LowDelayMpegSurround),
			45 => Ok(Self::SpatialAudioObjectCodingDialogueEnhancement),
			46 => Ok(Self::AudioSync),
			_ => Err(()),
		}
	}
}

/// An MP4 file's audio properties
///
/// Many fields are optional, as Lofty isn't suited to determine the properties of
/// *all* MP4 files. The most common cases (and some uncommon ones!) should be covered, though.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
#[non_exhaustive]
pub struct Mp4Properties {
	pub(crate) codec: Option<Mp4Codec>,
	pub(crate) extended_audio_object_type: Option<AudioObjectType>,
	pub(crate) duration: Duration,
	pub(crate) overall_bitrate: Option<u32>,
	pub(crate) audio_bitrate: Option<u32>,
	pub(crate) sample_rate: Option<u32>,
	pub(crate) bit_depth: Option<u8>,
	pub(crate) channels: Option<u8>,
	pub(crate) drm_protected: bool,
	pub(crate) ftyp: String,
}

impl From<Mp4Properties> for FileProperties {
	fn from(input: Mp4Properties) -> Self {
		Self {
			duration: input.duration,
			overall_bitrate: input.overall_bitrate,
			audio_bitrate: input.audio_bitrate,
			sample_rate: input.sample_rate,
			bit_depth: input.bit_depth,
			channels: input.channels,
			channel_mask: None,
		}
	}
}

impl Mp4Properties {
	/// Duration of the audio
	pub fn duration(&self) -> Duration {
		self.duration
	}

	/// Overall bitrate (kbps)
	pub fn overall_bitrate(&self) -> Option<u32> {
		self.overall_bitrate
	}

	/// Audio bitrate (kbps)
	pub fn audio_bitrate(&self) -> Option<u32> {
		self.audio_bitrate
	}

	/// Sample rate (Hz)
	pub fn sample_rate(&self) -> Option<u32> {
		self.sample_rate
	}

	/// Bits per sample
	pub fn bit_depth(&self) -> Option<u8> {
		self.bit_depth
	}

	/// Channel count
	pub fn channels(&self) -> Option<u8> {
		self.channels
	}

	/// Audio codec
	pub fn codec(&self) -> Option<Mp4Codec> {
		self.codec
	}

	/// Extended audio object type
	///
	/// This is only applicable to MP4 files with an Elementary Stream Descriptor.
	/// See [here](https://wiki.multimedia.cx/index.php?title=MPEG-4_Audio#Audio_Specific_Config) for
	/// more information.
	pub fn audio_object_type(&self) -> Option<AudioObjectType> {
		self.extended_audio_object_type
	}

	/// Whether or not the file is DRM protected
	pub fn is_drm_protected(&self) -> bool {
		self.drm_protected
	}

	/// The file format from ftyp's "major brand" (Ex. "M4A ")
	///
	/// # Examples
	///
	/// ```rust,no_run
	/// use lofty::config::ParseOptions;
	/// use lofty::file::AudioFile;
	/// use lofty::mp4::Mp4File;
	///
	/// # fn main() -> Result<(), lofty::error::FileParseError> {
	/// # let mut m4a_reader = std::io::Cursor::new(&[]);
	/// let m4a_file = Mp4File::read_from(&mut m4a_reader, ParseOptions::new())?;
	///
	/// assert_eq!(m4a_file.properties().ftyp(), "M4A ");
	/// # Ok(()) }
	/// ```
	pub fn ftyp(&self) -> &str {
		self.ftyp.as_ref()
	}
}

struct AudioTrak {
	mdhd: AtomInfo,
	minf: Option<AtomInfo>,
}

/// Search through all the traks to find the first one with audio
fn find_audio_trak<R>(
	reader: &mut AtomReader<R>,
	traks: &[AtomInfo],
) -> Result<AudioTrak, Mp4ParseError>
where
	R: Read + Seek,
{
	const IDENT: AtomIdent<'static> = AtomIdent::Fourcc(*b"mdia");

	let mut audio_track = false;
	let mut mdhd = None;
	let mut minf = None;

	// We have to search through the traks with a mdia atom to find the audio track
	for mdia in traks {
		if audio_track {
			break;
		}

		mdhd = None;
		minf = None;

		reader.seek(SeekFrom::Start(mdia.data_start()))?;

		let mut read = 8;
		while read < mdia.len {
			let Some(atom) = reader.next()? else { break };

			read += atom.len;

			if let AtomIdent::Fourcc(fourcc) = atom.ident {
				match &fourcc {
					b"mdhd" => {
						skip_atom(reader, atom.extended, atom.len)?;
						mdhd = Some(atom)
					},
					b"hdlr" => {
						if atom.len < 20 {
							log::warn!("Incomplete 'hdlr' atom, skipping");
							skip_atom(reader, atom.extended, atom.len)?;
							continue;
						}

						// The hdlr atom is followed by 8 zeros
						reader.seek(SeekFrom::Current(8))?;

						let mut handler_type = [0; 4];
						reader.read_exact(&mut handler_type)?;

						if &handler_type == b"soun" {
							audio_track = true
						}

						skip_atom(reader, atom.extended, atom.len - 12)?;
					},
					b"minf" => minf = Some(atom),
					_ => {
						skip_atom(reader, atom.extended, atom.len)?;
					},
				}

				continue;
			}

			skip_atom(reader, atom.extended, atom.len)?;
		}
	}

	if !audio_track {
		return Err(Mp4ParseError::message("file contains no audio tracks"));
	}

	let Some(mdhd) = mdhd else {
		return Err(
			AtomParseError::message(Some(IDENT), "audio track has no \"mdhd\" atom").into(),
		);
	};

	Ok(AudioTrak { mdhd, minf })
}

struct Mdhd {
	timescale: u32,
	duration: u64,
}

impl Mdhd {
	const IDENT: AtomIdent<'static> = AtomIdent::Fourcc(*b"mdhd");

	fn parse<R>(reader: &mut AtomReader<R>) -> Result<Self, AtomParseError>
	where
		R: Read + Seek,
	{
		fn parse_inner<R>(reader: &mut AtomReader<R>) -> Result<Mdhd, AtomParseError>
		where
			R: Read + Seek,
		{
			let version = reader.read_u8()?;
			let _flags = reader.read_uint(3)?;

			let (timescale, duration) = if version == 1 {
				// We don't care about these two values
				let _creation_time = reader.read_u64()?;
				let _modification_time = reader.read_u64()?;

				let timescale = reader.read_u32()?;
				let duration = reader.read_u64()?;

				(timescale, duration)
			} else {
				let _creation_time = reader.read_u32()?;
				let _modification_time = reader.read_u32()?;

				let timescale = reader.read_u32()?;
				let duration = reader.read_u32()?;

				(timescale, u64::from(duration))
			};

			Ok(Mdhd {
				timescale,
				duration,
			})
		}

		parse_inner(reader).map_err(|e| e.with_ident(Self::IDENT))
	}
}

// TODO: Estimate duration from stts?
//       Since this has the number of samples and the duration of each sample,
//       it would be pretty simple to do, and would help in the case that we have
//       no timescale available.
#[derive(Debug)]
struct SttsEntry {
	_sample_count: u32,
	sample_duration: u32,
}

#[derive(Debug)]
struct Stts {
	entries: Vec<SttsEntry>,
}

impl Stts {
	const IDENT: AtomIdent<'static> = AtomIdent::Fourcc(*b"stts");

	fn parse<R>(reader: &mut R) -> Result<Self, AtomParseError>
	where
		R: Read,
	{
		fn parse_inner<R>(reader: &mut R) -> Result<Stts, AtomParseError>
		where
			R: Read,
		{
			let _version_and_flags = reader.read_uint::<BigEndian>(4)?;

			let entry_count = reader.read_u32::<BigEndian>()?;
			let mut entries = Vec::try_with_capacity_stable(entry_count as usize)?;

			for _ in 0..entry_count {
				let sample_count = reader.read_u32::<BigEndian>()?;
				let sample_duration = reader.read_u32::<BigEndian>()?;

				entries.push(SttsEntry {
					_sample_count: sample_count,
					sample_duration,
				});
			}

			Ok(Stts { entries })
		}

		parse_inner(reader).map_err(|e| e.with_ident(Self::IDENT))
	}
}

/// The combined size of every sample in a track, from its `stsz` or `stz2` atom
struct SampleSizes {
	total: u64,
}

impl SampleSizes {
	/// Returns `None` if the table is malformed and `parse_mode` isn't strict
	///
	/// On success, this always leaves the reader at the end of the atom.
	fn parse<R>(
		reader: &mut AtomReader<R>,
		compact: bool,
		data_len: u64,
		parse_mode: ParsingMode,
	) -> Result<Option<Self>, AtomParseError>
	where
		R: Read + Seek,
	{
		// Version and flags (4), then the default sample size (`stsz`) or field size (`stz2`) (4),
		// then the sample count (4)
		const FIELDS_LEN: u64 = 12;

		if data_len < FIELDS_LEN {
			if parse_mode == ParsingMode::Strict {
				return Err(NotEnoughDataError::new(Some(FIELDS_LEN as usize)).into());
			}

			log::warn!("Incomplete sample size atom, skipping");
			reader.seek(SeekFrom::Current(data_len as i64))?;
			return Ok(None);
		}

		let _version_and_flags = reader.read_u32()?;
		let size_field = reader.read_u32()?;
		let sample_count = reader.read_u32()?;

		let field_bits = if compact {
			size_field & 0xFF
		} else if size_field == 0 {
			32
		} else {
			// Every sample is `size_field` bytes, and no table follows
			reader.seek(SeekFrom::Current((data_len - FIELDS_LEN) as i64))?;
			return Ok(Some(Self {
				total: u64::from(size_field) * u64::from(sample_count),
			}));
		};

		let table_len = (u64::from(sample_count) * u64::from(field_bits)).div_ceil(8);
		let table_fits = data_len - FIELDS_LEN >= table_len;
		if (compact && !matches!(field_bits, 4 | 8 | 16)) || !table_fits {
			if parse_mode == ParsingMode::Strict {
				return Err(AtomParseError::message(
					None,
					"invalid field size or truncated sample size table",
				));
			}

			log::warn!("Invalid field size or truncated sample size table, skipping");
			reader.seek(SeekFrom::Current((data_len - FIELDS_LEN) as i64))?;
			return Ok(None);
		}

		// The table can have millions of entries, so it's read in chunks
		let mut buf = [0; 4096];
		let mut total = 0u64;
		let mut remaining = table_len;
		while remaining > 0 {
			let chunk = &mut buf[..remaining.min(4096) as usize];
			reader.read_exact(chunk)?;
			remaining -= chunk.len() as u64;

			total += match field_bits {
				4 => chunk
					.iter()
					.map(|b| u64::from(b >> 4) + u64::from(b & 0xF))
					.sum::<u64>(),
				8 => chunk.iter().copied().map(u64::from).sum(),
				16 => chunk
					.as_chunks::<2>()
					.0
					.iter()
					.map(|b| u64::from(u16::from_be_bytes(*b)))
					.sum(),
				_ => chunk
					.as_chunks::<4>()
					.0
					.iter()
					.map(|b| u64::from(u32::from_be_bytes(*b)))
					.sum(),
			};
		}

		reader.seek(SeekFrom::Current(
			(data_len - FIELDS_LEN - table_len) as i64,
		))?;

		Ok(Some(Self { total }))
	}
}

struct Minf {
	stsd_data: Vec<u8>,
	stts: Option<Stts>,
	sample_sizes: Option<SampleSizes>,
}

impl Minf {
	const IDENT: AtomIdent<'static> = AtomIdent::Fourcc(*b"minf");

	fn parse<R>(
		reader: &mut AtomReader<R>,
		len: u64,
		parse_mode: ParsingMode,
	) -> Result<Option<Self>, AtomParseError>
	where
		R: Read + Seek,
	{
		fn parse_inner<R>(
			reader: &mut AtomReader<R>,
			len: u64,
			parse_mode: ParsingMode,
		) -> Result<Option<Minf>, AtomParseError>
		where
			R: Read + Seek,
		{
			let Some(stbl) = find_child_atom(reader, len, *b"stbl", parse_mode)? else {
				return Ok(None);
			};

			let mut stsd_data = None;
			let mut stts = None;
			let mut sample_sizes = None;

			let mut read = 0;
			while read < stbl.data_len() {
				let Some(atom) = reader.next()? else { break };

				read += atom.len;

				if let AtomIdent::Fourcc(fourcc) = atom.ident {
					match &fourcc {
						b"stsd" => {
							fn parse_stsd<R>(
								reader: &mut AtomReader<R>,
								atom: &AtomInfo,
							) -> Result<Vec<u8>, AtomParseError>
							where
								R: Read + Seek,
							{
								let mut stsd = try_vec![0; atom.data_len() as usize]?;
								reader.read_exact(&mut stsd)?;
								Ok(stsd)
							}

							stsd_data = Some(
								parse_stsd(reader, &atom).map_err(|e| e.with_ident(atom.ident))?,
							);
						},
						b"stts" => stts = Some(Stts::parse(reader)?),
						b"stsz" | b"stz2" => {
							let compact = &fourcc == b"stz2";
							sample_sizes =
								SampleSizes::parse(reader, compact, atom.data_len(), parse_mode)
									.map_err(|e| e.with_ident(atom.ident))?;
						},
						_ => {
							skip_atom(reader, atom.extended, atom.len)?;
						},
					}

					continue;
				}
			}

			let Some(stsd_data) = stsd_data else {
				return Ok(None);
			};

			Ok(Some(Minf {
				stsd_data,
				stts,
				sample_sizes,
			}))
		}

		parse_inner(reader, len, parse_mode).map_err(|e| e.with_ident_if_not_present(Self::IDENT))
	}
}

const STSD_IDENT: AtomIdent<'static> = AtomIdent::Fourcc(*b"stsd");

fn read_stsd<R>(
	reader: &mut AtomReader<R>,
	properties: &mut Mp4Properties,
) -> Result<(), AtomParseError>
where
	R: Read + Seek,
{
	const MIN_SUPPORTED_ENTRY_VERSION: u16 = 0;
	const MAX_SUPPORTED_ENTRY_VERSION: u16 = 2;

	fn read_inner<R>(
		reader: &mut AtomReader<R>,
		properties: &mut Mp4Properties,
	) -> Result<(), AtomParseError>
	where
		R: Read + Seek,
	{
		// Skipping 4 bytes
		// Version (1)
		// Flags (3)
		reader.seek(SeekFrom::Current(4))?;
		let num_sample_entries = reader.read_u32()?;

		for _ in 0..num_sample_entries {
			let Some(atom) = reader.next()? else {
				// ident gets set later
				return Err(AtomParseError::message(None, "expected sample entry atom"));
			};

			if atom.extended {
				return Err(AtomParseError::message(
					None,
					"extended atoms are not supported in `stsd`",
				));
			}

			let AtomIdent::Fourcc(ref descriptor_format) = atom.ident else {
				return Err(AtomParseError::message(None, "unexpected freeform atom"));
			};

			// Skipping 8 bytes
			// Reserved (6)
			// Data reference index (2)
			reader.seek(SeekFrom::Current(8))?;

			let stsd_version = reader.read_u16()?;
			if !(MIN_SUPPORTED_ENTRY_VERSION..=MAX_SUPPORTED_ENTRY_VERSION).contains(&stsd_version)
			{
				return Err(AtomParseError::message(None, "unsupported `stsd` version"));
			}

			// Skipping 6 bytes
			// Revision level (2)
			// Vendor (4)
			reader.seek(SeekFrom::Current(6))?;

			properties.channels = Some(reader.read_u16()? as u8);

			// Skipping 6 bytes
			// Sample size (2)
			// Compression ID (2)
			// Packet size (2)
			reader.seek(SeekFrom::Current(6))?;

			// 16.16 fixed point number
			properties.sample_rate = Some(reader.read_u32()? >> 16);

			let mut offset = reader.stream_position()?;
			if stsd_version == 1 {
				// Skipping 16 bytes
				// Samples per packet (4)
				// Bytes per packet (4)
				// Bytes per frame (4)
				// Bytes per sample (4)
				offset = reader.seek(SeekFrom::Current(16))?;
			} else if stsd_version == 2 {
				let extension_struct_size = reader.read_u32()?;

				// Skipping (at least) 32 bytes
				// Sample rate 64 (8)
				// Channel count (4)
				// Reserved (4)
				// Bits per channel (4)
				// Format specific flags (4)
				// Bytes per audio packet (4)
				// LPCM frames per audio packet (4)
				// Struct size (variable)
				offset = reader.seek(SeekFrom::Current(32 + i64::from(extension_struct_size)))?;
			}

			match descriptor_format {
				b"mp4a" => mp4a_properties(reader, properties)
					.map_err(|e| e.with_ident_if_not_present(AtomIdent::Fourcc(*b"mp4a")))?,
				b"alac" => alac_properties(reader, properties)
					.map_err(|e| e.with_ident_if_not_present(AtomIdent::Fourcc(*b"alac")))?,
				b"fLaC" => flac_properties(reader, properties)
					.map_err(|e| e.with_ident_if_not_present(AtomIdent::Fourcc(*b"fLaC")))?,
				// Maybe do these?
				// TODO: dops (opus)
				// TODO: wave (https://developer.apple.com/library/archive/documentation/QuickTime/QTFF/QTFFChap3/qtff3.html#//apple_ref/doc/uid/TP40000939-CH205-134202)

				// Special case to detect encrypted files
				b"drms" => {
					properties.drm_protected = true;
					skip_atom(reader, false, offset - atom.start)
						.map_err(|e| e.with_ident(atom.ident))?;
					continue;
				},
				_ => {
					log::warn!(
						"Found unsupported sample entry: {:?}",
						descriptor_format.escape_ascii().to_string()
					);
					skip_atom(reader, false, offset - atom.start)?;
					continue;
				},
			}

			// We only want to read the properties of the first stream
			// that we can actually recognize
			break;
		}

		Ok(())
	}

	read_inner(reader, properties).map_err(|e| e.with_ident_if_not_present(STSD_IDENT))
}

pub(super) fn read_properties<R>(
	reader: &mut AtomReader<R>,
	traks: &[AtomInfo],
	file_length: u64,
	parse_mode: ParsingMode,
) -> Result<Mp4Properties, Mp4ParseError>
where
	R: Read + Seek,
{
	// We need the mdhd and minf atoms from the audio track
	let AudioTrak { mdhd, minf } = find_audio_trak(reader, traks)?;

	reader.seek(SeekFrom::Start(mdhd.data_start()))?;
	let Mdhd {
		timescale,
		duration,
	} = Mdhd::parse(reader)?;

	// We create the properties here, since it is possible the other information isn't available
	let mut properties = Mp4Properties::default();

	if timescale > 0 {
		let duration_millis = (duration * 1000).div_round(u64::from(timescale));
		properties.duration = Duration::from_millis(duration_millis);
	}

	// We need an `mdhd` atom at the bare minimum, everything else can be optional.
	let Some(minf_info) = minf else {
		return Ok(properties);
	};

	reader.seek(SeekFrom::Start(minf_info.data_start()))?;
	let Some(Minf {
		stsd_data,
		stts,
		sample_sizes,
	}) = Minf::parse(reader, minf_info.data_len(), parse_mode)?
	else {
		return Ok(properties);
	};

	// `stsd` contains the majority of the audio properties
	let mut cursor = Cursor::new(&*stsd_data);
	let mut stsd_reader = AtomReader::new(&mut cursor, parse_mode)?;
	read_stsd(&mut stsd_reader, &mut properties)?;

	// We do the mdat check up here, so we have access to the entire file
	if duration > 0 {
		// TODO: We should keep track of the `mdat` length when first reading the file.
		//       This extra read is unnecessary.
		let mdat_len;
		match mdat_length(reader) {
			Ok(len) => mdat_len = len,
			Err(err) => {
				if parse_mode == ParsingMode::Strict {
					return Err(err);
				}

				log::warn!("No \"mdat\" atom found, any audio properties will be useless.");
				return Ok(properties);
			},
		}

		let stts_specifies_duration = stts
			.is_some_and(|stts| !(stts.entries.len() == 1 && stts.entries[0].sample_duration == 1));

		// Tracks with a single 1-tick `stts` entry (PCM) keep the older `mdat` estimate, since
		// writers may not store their sample sizes in bytes. A table larger than the file belongs
		// to a truncated or corrupt file.
		let audio_len = match sample_sizes {
			Some(SampleSizes { total })
				if stts_specifies_duration && total > 0 && total <= file_length =>
			{
				total
			},
			_ => mdat_len,
		};

		if stts_specifies_duration {
			// We do a basic audio bitrate calculation below for each stream type.
			// Up here, we can do a more accurate calculation if the duration is available.
			let audio_bitrate_bps = (((u128::from(audio_len) * 8) * u128::from(timescale))
				/ u128::from(duration)) as u32;

			// kb/s
			properties.audio_bitrate = Some(audio_bitrate_bps / 1000);
		}

		// TODO: We need to eventually calculate the duration from the stts atom
		//       if there is no timescale available.
		let duration_millis = properties.duration.as_millis();
		if duration_millis == 0 {
			log::warn!("Duration is 0, unable to calculate bitrate");
			return Ok(properties);
		}

		let overall_bitrate = u128::from(file_length * 8) / duration_millis;
		properties.overall_bitrate = Some(overall_bitrate as u32);

		if matches!(properties.audio_bitrate, None | Some(0)) {
			log::warn!("Estimating audio bitrate from audio data size");

			properties.audio_bitrate = Some((u128::from(audio_len) * 8 / duration_millis) as u32);
		}
	}

	Ok(properties)
}

// https://wiki.multimedia.cx/index.php?title=MPEG-4_Audio#Sampling_Frequencies
pub(crate) const SAMPLE_RATES: [u32; 15] = [
	96000, 88200, 64000, 48000, 44100, 32000, 24000, 22050, 16000, 12000, 11025, 8000, 7350, 0, 0,
];

fn mp4a_properties<R>(
	stsd: &mut AtomReader<R>,
	properties: &mut Mp4Properties,
) -> Result<(), AtomParseError>
where
	R: Read + Seek,
{
	const ELEMENTARY_DESCRIPTOR_TAG: u8 = 0x03;
	const DECODER_CONFIG_TAG: u8 = 0x04;
	const DECODER_SPECIFIC_DESCRIPTOR_TAG: u8 = 0x05;

	// Set the codec to AAC, which is a good guess if we fail before reaching the `esds`
	properties.codec = Some(Mp4Codec::AAC);

	// This information is often followed by an esds (elementary stream descriptor) atom containing the bitrate
	let Ok(Some(esds)) = stsd.next() else {
		return Ok(());
	};

	if esds.ident != AtomIdent::Fourcc(*b"esds") {
		return Ok(());
	}

	// There are 4 bytes we expect to be zeroed out
	// Version (1)
	// Flags (3)
	//
	// Otherwise, we don't know how to handle it, and can simply bail.
	if stsd.read_u32()? != 0 {
		return Ok(());
	}

	let descriptor = Descriptor::read(stsd)?;
	if descriptor.tag == ELEMENTARY_DESCRIPTOR_TAG {
		// Skipping 3 bytes
		// Elementary stream ID (2)
		// Flags (1)
		stsd.seek(SeekFrom::Current(3))?;

		// There is another descriptor embedded in the previous one
		let descriptor = Descriptor::read(stsd)?;
		if descriptor.tag == DECODER_CONFIG_TAG {
			let codec = stsd.read_u8()?;

			properties.codec = match codec {
				0x40 | 0x41 | 0x66 | 0x67 | 0x68 => Some(Mp4Codec::AAC),
				0x69 | 0x6B => Some(Mp4Codec::MP3),
				_ => None,
			};

			// Skipping 8 bytes
			// Stream type (1)
			// Buffer size (3)
			// Max bitrate (4)
			stsd.seek(SeekFrom::Current(8))?;

			let average_bitrate = stsd.read_u32()?;

			// Yet another descriptor to check
			let descriptor = Descriptor::read(stsd)?;
			if descriptor.tag == DECODER_SPECIFIC_DESCRIPTOR_TAG {
				// https://wiki.multimedia.cx/index.php?title=MPEG-4_Audio#Audio_Specific_Config
				//
				// 5 bits: object type
				// if (object type == 31)
				//     6 bits + 32: object type
				// 4 bits: frequency index
				// if (frequency index == 15)
				//     24 bits: frequency
				// 4 bits: channel configuration
				let byte_a = stsd.read_u8()?;
				let byte_b = stsd.read_u8()?;

				let mut object_type = byte_a >> 3;
				let mut frequency_index = ((byte_a & 0x07) << 1) | (byte_b >> 7);
				let mut channel_conf = (byte_b >> 3) & 0x0F;

				let mut extended_object_type = false;
				if object_type == 31 {
					extended_object_type = true;

					object_type = 32 + ((byte_a & 7) | (byte_b >> 5));
					frequency_index = (byte_b >> 1) & 0x0F;
				}

				properties.extended_audio_object_type = Some(
					AudioObjectType::try_from(object_type)
						.map_err(|_| AtomParseError::message(None, "invalid audio object type"))?,
				);

				match frequency_index {
					// 15 means the sample rate is stored in the next 24 bits
					0x0F => {
						let sample_rate;
						let explicit_sample_rate = stsd.read_u24()?;
						if extended_object_type {
							sample_rate = explicit_sample_rate >> 1;
							channel_conf = ((explicit_sample_rate >> 4) & 0x0F) as u8;
						} else {
							sample_rate = explicit_sample_rate << 1;
							let byte_c = stsd.read_u8()?;

							channel_conf =
								((explicit_sample_rate & 0x80) as u8 | (byte_c >> 1)) & 0x0F;
						}

						// Just use the sample rate we already read above if this is invalid
						if sample_rate > 0 {
							properties.sample_rate = Some(sample_rate);
						}
					},
					i if i < SAMPLE_RATES.len() as u8 => {
						properties.sample_rate = Some(SAMPLE_RATES[i as usize]);

						if extended_object_type {
							let byte_c = stsd.read_u8()?;
							channel_conf = (byte_b & 1) | (byte_c & 0xE0);
						} else {
							channel_conf = (byte_b >> 3) & 0x0F;
						}
					},
					// Keep the sample rate we read above
					_ => {},
				}

				// The channel configuration isn't always set, at least when testing with
				// the Audio Lossless Coding reference software
				if channel_conf > 0 {
					properties.channels = Some(channel_conf);
				}

				// We just check for ALS here, might extend it for more codes eventually
				if object_type == 36 {
					let mut ident = [0; 5];
					stsd.read_exact(&mut ident)?;

					if &ident == b"\0ALS\0" {
						properties.sample_rate = Some(stsd.read_u32()?);

						// Sample count
						stsd.seek(SeekFrom::Current(4))?;
						properties.channels = Some(stsd.read_u16()? as u8 + 1);
					}
				}
			}

			if average_bitrate > 0 || properties.duration.is_zero() {
				properties.audio_bitrate = Some(average_bitrate / 1000);
			}
		}
	}

	Ok(())
}

fn alac_properties<R>(
	stsd: &mut AtomReader<R>,
	properties: &mut Mp4Properties,
) -> Result<(), AtomParseError>
where
	R: Read + Seek,
{
	// With ALAC, we can expect the length to be exactly 88 (80 here since we removed the size and identifier)
	if stsd.len() != 80 {
		return Ok(());
	}

	// Unlike the "mp4a" atom, we cannot read the data that immediately follows it
	// For ALAC, we have to skip the first "alac" atom entirely, and read the one that
	// immediately follows it.
	let Ok(Some(alac)) = stsd.next() else {
		return Ok(());
	};

	if alac.ident != AtomIdent::Fourcc(*b"alac") {
		return Ok(());
	}

	properties.codec = Some(Mp4Codec::ALAC);

	// Skipping 9 bytes
	// Version (4)
	// Samples per frame (4)
	// Compatible version (1)
	stsd.seek(SeekFrom::Current(9))?;

	// Sample size (1)
	let sample_size = stsd.read_u8()?;
	properties.bit_depth = Some(sample_size);

	// Skipping 3 bytes
	// Rice history mult (1)
	// Rice initial history (1)
	// Rice parameter limit (1)
	stsd.seek(SeekFrom::Current(3))?;

	properties.channels = Some(stsd.read_u8()?);

	// Skipping 6 bytes
	// Max run (2)
	// Max frame size (4)
	stsd.seek(SeekFrom::Current(6))?;

	properties.audio_bitrate = Some(stsd.read_u32()? / 1000);
	properties.sample_rate = Some(stsd.read_u32()?);

	Ok(())
}

fn flac_properties<R>(
	stsd: &mut AtomReader<R>,
	properties: &mut Mp4Properties,
) -> Result<(), AtomParseError>
where
	R: Read + Seek,
{
	properties.codec = Some(Mp4Codec::FLAC);

	// There should be a dfla atom, but it's not worth erroring if absent.
	let Some(dfla) = stsd.next()? else {
		return Ok(());
	};

	if dfla.ident != AtomIdent::Fourcc(*b"dfLa") {
		return Ok(());
	}

	// Skipping 4 bytes
	//
	// Version (1)
	// Flags (3)
	stsd.seek(SeekFrom::Current(4))?;

	if dfla.len - 12 < 18 {
		// The atom isn't long enough to hold a STREAMINFO block, also not worth an error.
		return Ok(());
	}

	let stream_info_block = crate::flac::block::Block::read(stsd, |_| true)
		.map_err(|e| AtomParseError::new(STSD_IDENT, e.into()))?;
	let flac_properties =
		crate::flac::properties::read_properties(&mut &stream_info_block.content[..], 0, 0)?;

	properties.sample_rate = Some(flac_properties.sample_rate);
	properties.bit_depth = Some(flac_properties.bit_depth);
	properties.channels = Some(flac_properties.channels);

	// Bitrate values are calculated later...

	Ok(())
}

// Used to calculate the bitrate, when it isn't readily available to us
fn mdat_length<R>(reader: &mut AtomReader<R>) -> Result<u64, Mp4ParseError>
where
	R: Read + Seek,
{
	reader.rewind()?;

	while let Ok(Some(atom)) = reader.next() {
		if atom.ident == AtomIdent::Fourcc(*b"mdat") {
			return Ok(atom.data_len());
		}

		skip_atom(reader, atom.extended, atom.len)?;
	}

	Err(Mp4ParseError::message(
		"file does not contain an \"mdat\" atom",
	))
}

struct Descriptor {
	tag: u8,
	_size: u32,
}

impl Descriptor {
	fn read<R: Read>(reader: &mut R) -> Result<Descriptor, AtomParseError> {
		let tag = reader.read_u8()?;

		// https://github.com/FFmpeg/FFmpeg/blob/84f5583078699e96b040f4f41b39720b683326d0/libavformat/isom.c#L283
		let mut size: u32 = 0;
		for _ in 0..4 {
			let b = reader.read_u8()?;
			size = (size << 7) | u32::from(b & 0x7F);
			if b & 0x80 == 0 {
				break;
			}
		}

		Ok(Descriptor { tag, _size: size })
	}
}

#[cfg(test)]
mod tests {
	use super::SampleSizes;
	use crate::config::ParsingMode;
	use crate::mp4::read::AtomReader;

	use std::io::{Cursor, Seek};

	/// Parses an atom body followed by a marker, checking that the reader stops at the marker
	fn parse(compact: bool, body: &[u8], parse_mode: ParsingMode) -> Option<u64> {
		let mut data = body.to_vec();
		data.extend_from_slice(b"NEXT");

		let mut reader = AtomReader::new(Cursor::new(data), parse_mode).unwrap();
		let sizes = SampleSizes::parse(&mut reader, compact, body.len() as u64, parse_mode)
			.expect("sample sizes should parse");

		assert_eq!(reader.stream_position().unwrap(), body.len() as u64);
		sizes.map(|sizes| sizes.total)
	}

	fn stsz(sample_size: u32, entries: &[u32]) -> Vec<u8> {
		let mut body = vec![0; 4];
		body.extend(sample_size.to_be_bytes());
		body.extend((entries.len() as u32).to_be_bytes());
		for entry in entries {
			body.extend(entry.to_be_bytes());
		}

		body
	}

	fn stz2(field_size: u8, sample_count: u32, table: &[u8]) -> Vec<u8> {
		let mut body = vec![0; 7];
		body.push(field_size);
		body.extend(sample_count.to_be_bytes());
		body.extend_from_slice(table);
		body
	}

	#[test_log::test]
	fn stsz_constant_size() {
		// Version and flags, a sample size of 4, then a sample count of 220,500 with no table
		let body = b"\
\x00\x00\x00\x00\
\x00\x00\x00\x04\
\x00\x03\x5D\x54";

		assert_eq!(parse(false, body, ParsingMode::Strict), Some(882_000));
	}

	#[test_log::test]
	fn stsz_table() {
		let body = stsz(0, &[100, 200, u32::MAX]);
		assert_eq!(
			parse(false, &body, ParsingMode::Strict),
			Some(300 + u64::from(u32::MAX))
		);
	}

	#[test_log::test]
	fn stsz_table_larger_than_buffer() {
		let entries = vec![3; 5000];
		let body = stsz(0, &entries);
		assert_eq!(parse(false, &body, ParsingMode::Strict), Some(15_000));
	}

	#[test_log::test]
	fn stz2_field_sizes() {
		// Three 4-bit entries (1, 2, 3), with the last byte padded
		let body = stz2(4, 3, &[0x12, 0x30]);
		assert_eq!(parse(true, &body, ParsingMode::Strict), Some(6));

		let body = stz2(8, 3, &[10, 20, 255]);
		assert_eq!(parse(true, &body, ParsingMode::Strict), Some(285));

		let body = stz2(16, 2, &[0x01, 0x00, 0xFF, 0xFF]);
		assert_eq!(parse(true, &body, ParsingMode::Strict), Some(256 + 65535));
	}

	#[test_log::test]
	fn trailing_bytes_are_skipped() {
		let mut body = stsz(0, &[7, 8]);
		body.extend_from_slice(&[0xAA; 5]);
		assert_eq!(parse(false, &body, ParsingMode::Strict), Some(15));
	}

	#[test_log::test]
	fn malformed_tables() {
		let truncated = {
			let mut body = stsz(0, &[1, 2, 3]);
			body.truncate(body.len() - 2);
			body
		};
		let bad_field_size = stz2(12, 2, &[0; 3]);
		let stz2_32_bit = stz2(32, 1, &[0; 4]);
		let too_short = vec![0; 8];

		for (compact, body) in [
			(false, &truncated),
			(true, &bad_field_size),
			(true, &stz2_32_bit),
			(false, &too_short),
		] {
			assert_eq!(parse(compact, body, ParsingMode::BestAttempt), None);
			assert_eq!(parse(compact, body, ParsingMode::Relaxed), None);

			let mut reader =
				AtomReader::new(Cursor::new(body.clone()), ParsingMode::Strict).unwrap();
			assert!(
				SampleSizes::parse(&mut reader, compact, body.len() as u64, ParsingMode::Strict)
					.is_err()
			);
		}
	}
}
