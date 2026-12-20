use super::atom_info::{AtomIdent, AtomInfo};
use super::ilst::Ilst;
use super::ilst::read::parse_ilst;
use super::read::{AtomReader, meta_is_full};
use crate::config::ParseOptions;
use crate::error::TagParseError;
use crate::mp4::error::Mp4ParseError;
use crate::mp4::ilst::error::IlstParseError;

use std::io::{Read, Seek};

pub(crate) struct Moov {
	// Represents the trak.mdia atom
	pub(crate) traks: Vec<AtomInfo>,
	// Represents a parsed moov.udta.meta.ilst
	pub(crate) ilst: Option<Ilst>,
}

impl Moov {
	pub(super) fn find<R>(reader: &mut AtomReader<R>) -> Result<AtomInfo, Mp4ParseError>
	where
		R: Read + Seek,
	{
		let mut moov = None;

		while let Ok(Some(atom)) = reader.next() {
			if atom.info().ident == AtomIdent::Fourcc(*b"moov") {
				moov = Some(atom.into_info());
				break;
			}
		}

		moov.ok_or_else(Mp4ParseError::missing_moov)
	}

	pub(super) fn parse<R>(
		reader: &mut AtomReader<R>,
		parse_options: ParseOptions,
	) -> Result<Self, Mp4ParseError>
	where
		R: Read + Seek,
	{
		let mut traks = Vec::new();
		let mut ilst = None;

		while let Ok(Some(mut atom)) = reader.next() {
			if let AtomIdent::Fourcc(fourcc) = atom.info().ident {
				match &fourcc {
					b"trak" if parse_options.read_properties => {
						// All we need from here is trak.mdia
						if let Some(mdia) = atom.find_child(*b"mdia")? {
							traks.push(mdia);
						}
					},
					b"udta" if parse_options.read_tags => {
						let ilst_parsed = ilst_from_udta(&mut atom.children(), parse_options)
							.map_err(TagParseError::from)?;
						if let Some(ilst_parsed) = ilst_parsed {
							let Some(mut existing_ilst) = ilst else {
								ilst = Some(ilst_parsed);
								continue;
							};

							log::warn!("Multiple `ilst` atoms found, combining them");
							for atom in ilst_parsed.atoms {
								existing_ilst.insert(atom);
							}

							ilst = Some(existing_ilst);
						}
					},
					_ => {},
				}

				continue;
			}
		}

		Ok(Self { traks, ilst })
	}
}

fn ilst_from_udta<R>(
	reader: &mut AtomReader<R>,
	parse_options: ParseOptions,
) -> Result<Option<Ilst>, IlstParseError>
where
	R: Read + Seek,
{
	let Some(mut meta) = reader.find(*b"meta")? else {
		return Ok(None);
	};

	// It's possible for the `meta` atom to be non-full,
	// so we have to check for that case
	let _full_meta_atom = meta_is_full(&mut meta)?;

	let mut meta_reader = meta.children();
	let Some(mut ilst) = meta_reader.find(*b"ilst")? else {
		return Ok(None);
	};

	parse_ilst(&mut ilst, parse_options).map(Some)
}
