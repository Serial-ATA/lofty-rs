mod atom_reader;

use super::Mp4File;
use super::atom_info::AtomIdent;
use super::moov::Moov;
use super::properties::Mp4Properties;
use crate::config::ParseOptions;
use crate::error::{NotEnoughDataError, UnknownFormatError};
use crate::mp4::error::{AtomParseError, Mp4ParseError};
use crate::util::text::utf8_decode_str;

use std::io::{Read, Seek, SeekFrom};

use byteorder::{BigEndian, ReadBytesExt};

pub(super) use atom_reader::{AtomHandle, AtomReader};

pub(in crate::mp4) fn verify_mp4<R>(reader: &mut AtomReader<R>) -> Result<String, Mp4ParseError>
where
	R: Read + Seek,
{
	let Some(mut atom) = reader.next()? else {
		return Err(UnknownFormatError.into());
	};

	if atom.info().ident != AtomIdent::Fourcc(*b"ftyp") {
		return Err(UnknownFormatError.into());
	}

	// size + identifier + major brand
	// There *should* be more, but this is all we need from it
	if atom.info().len < 12 {
		return Err(NotEnoughDataError::new(Some(12)).into());
	}

	let mut major_brand = [0u8; 4];
	atom.read_exact(&mut major_brand)?;

	let major_brand = utf8_decode_str(&major_brand)
		.map(ToOwned::to_owned)
		.map_err(|_| Mp4ParseError::message("malformed ftyp major brand"))?;

	log::debug!("Verified to be an MP4 file. Major brand: {}", major_brand);
	Ok(major_brand)
}

pub(crate) fn read_from<R>(
	data: &mut R,
	parse_options: ParseOptions,
) -> Result<Mp4File, Mp4ParseError>
where
	R: Read + Seek,
{
	let mut reader = AtomReader::new(data, parse_options.parsing_mode)?;
	let file_length = reader.len();

	let ftyp = verify_mp4(&mut reader)?;

	// Find the `moov` atom and parse its children
	let moov_info = Moov::find(&mut reader)?;
	reader.seek(SeekFrom::Start(moov_info.start))?;
	let mut moov_atom = reader.next()?.ok_or_else(Mp4ParseError::missing_moov)?;
	let moov = Moov::parse(&mut moov_atom.children(), parse_options)?;

	let mut properties = if parse_options.read_properties {
		super::properties::read_properties(
			&mut reader,
			&moov.traks,
			file_length,
			parse_options.parsing_mode,
		)?
	} else {
		Mp4Properties::default()
	};
	properties.ftyp = ftyp;

	Ok(Mp4File {
		ilst_tag: moov.ilst,
		properties,
	})
}

/// Check if the `meta` atom is "full"
///
/// A full `meta` atom _should_ have the following:
///
/// * Size (4)
/// * Ident (4) ("meta")
/// * Version (1)
/// * Flags (3)
///
/// However, some encoders write it as a normal atom:
///
/// * Size (4)
/// * Ident (4) ("meta")
pub(super) fn meta_is_full<R>(reader: &mut R) -> Result<bool, AtomParseError>
where
	R: Read + Seek,
{
	// If this is a normal atom, this'll be the size of the next atom
	let _version_flags = reader.read_u32::<BigEndian>()?;

	// Check if the next four bytes is one of the nested `meta` atoms
	let mut possible_ident = [0; 4];
	reader.read_exact(&mut possible_ident)?;

	match &possible_ident {
		b"hdlr" | b"ilst" | b"mhdr" | b"ctry" | b"lang" => {
			log::warn!("File contains a non-full 'meta' atom");

			reader.seek(SeekFrom::Current(-8))?;
			Ok(false)
		},
		_ => {
			reader.seek(SeekFrom::Current(-4))?;
			Ok(true)
		},
	}
}
