use crate::temp_file;
use crate::util::get_file;

use std::io::Seek;

use lofty::config::{ParseOptions, WriteOptions};
use lofty::file::AudioFile;
use lofty::id3::v2::{Id3v2Tag, Id3v2Version};
use lofty::iff::dff::{DffFile, DffTextChunks};
use lofty::io::Length;
use lofty::prelude::Accessor;
use lofty::tag::{TagExt, TagType};

#[test_log::test]
fn test_properties() {
	let f = get_file::<DffFile>("tests/taglib/data/empty10ms.dff");
	assert_eq!(f.properties().duration().as_secs(), 0);
	assert_eq!(f.properties().duration().as_millis(), 10);
	assert_eq!(f.properties().audio_bitrate(), 5644);
	assert_eq!(f.properties().channels(), 2);
	assert_eq!(f.properties().sample_rate(), 2_822_400);
	assert_eq!(f.properties().sample_count(), 28224);
}

#[test_log::test]
fn test_tags() {
	let mut file = temp_file!("tests/taglib/data/empty10ms.dff");

	{
		let mut f = DffFile::read_from(&mut file, ParseOptions::new()).unwrap();
		file.rewind().unwrap();

		assert!(f.id3v2().is_none());
		let mut tag = Id3v2Tag::new();
		tag.set_artist(String::from("The Artist"));
		f.set_id3v2(tag);

		f.save_to(&mut file, WriteOptions::default()).unwrap();
	}
	file.rewind().unwrap();
	{
		let f = DffFile::read_from(&mut file, ParseOptions::new()).unwrap();
		assert_eq!(f.id3v2().unwrap().artist().as_deref(), Some("The Artist"));
	}
}

#[test_log::test]
fn test_save_id3v2() {
	let mut file = temp_file!("tests/taglib/data/empty10ms.dff");

	{
		let mut f = DffFile::read_from(&mut file, ParseOptions::new()).unwrap();
		file.rewind().unwrap();

		assert!(f.id3v2().is_none());
		let mut tag = Id3v2Tag::new();
		tag.set_title(String::from("TitleXXX"));
		f.set_id3v2(tag);

		f.save_to(&mut file, WriteOptions::default()).unwrap();
	}
	file.rewind().unwrap();
	{
		let mut f = DffFile::read_from(&mut file, ParseOptions::new()).unwrap();
		file.rewind().unwrap();

		assert_eq!(f.id3v2().unwrap().title().as_deref(), Some("TitleXXX"));
		f.id3v2_mut().unwrap().remove_title();

		f.save_to(&mut file, WriteOptions::default()).unwrap();
	}
	file.rewind().unwrap();
	{
		let mut f = DffFile::read_from(&mut file, ParseOptions::new()).unwrap();
		file.rewind().unwrap();

		assert!(f.id3v2().is_none());

		let mut tag = Id3v2Tag::new();
		tag.set_title(String::from("TitleXXX"));
		f.set_id3v2(tag);

		f.save_to(&mut file, WriteOptions::default()).unwrap();
	}
	file.rewind().unwrap();
	{
		let mut f = DffFile::read_from(&mut file, ParseOptions::new()).unwrap();
		file.rewind().unwrap();

		assert_eq!(f.id3v2().unwrap().title().as_deref(), Some("TitleXXX"));
		f.id3v2_mut().unwrap().remove_title();

		f.save_to(&mut file, WriteOptions::default()).unwrap();
	}
}

#[test_log::test]
fn test_save_id3v23() {
	let mut file = temp_file!("tests/taglib/data/empty10ms.dff");

	let xxx = "X".repeat(254);
	{
		let mut f = DffFile::read_from(&mut file, ParseOptions::new()).unwrap();
		file.rewind().unwrap();

		assert!(f.id3v2().is_none());
		let mut tag = Id3v2Tag::new();
		tag.set_title(xxx.clone());
		tag.set_artist(String::from("Artist A"));
		f.set_id3v2(tag);

		f.save_to(&mut file, WriteOptions::default().use_id3v23(true))
			.unwrap();
	}
	file.rewind().unwrap();
	{
		let f = DffFile::read_from(&mut file, ParseOptions::new()).unwrap();
		file.rewind().unwrap();

		assert_eq!(f.id3v2().unwrap().original_version(), Id3v2Version::V3);
		assert_eq!(f.id3v2().unwrap().artist().as_deref(), Some("Artist A"));
		assert_eq!(f.id3v2().unwrap().title().as_deref(), Some(&*xxx));
	}
}

#[test_log::test]
fn test_strip() {
	let mut file = temp_file!("tests/taglib/data/empty10ms.dff");

	// Strip all
	{
		let mut f = DffFile::read_from(&mut file, ParseOptions::new()).unwrap();
		file.rewind().unwrap();

		let mut id3v2 = Id3v2Tag::new();
		id3v2.set_artist(String::from("X"));
		f.set_id3v2(id3v2);

		let mut text_chunks = DffTextChunks::new();
		text_chunks.set_artist(String::from("Y"));
		f.set_text_chunks(text_chunks);

		f.save_to(&mut file, WriteOptions::default()).unwrap();
	}
	file.rewind().unwrap();
	{
		let f = DffFile::read_from(&mut file, ParseOptions::new()).unwrap();
		file.rewind().unwrap();

		assert!(f.id3v2().is_some());
		assert!(f.text_chunks().is_some());

		for tag_type in f.tag_types() {
			tag_type
				.remove_from(&mut file, WriteOptions::new())
				.unwrap();
			file.rewind().unwrap();
		}
	}
	file.rewind().unwrap();
	{
		let f = DffFile::read_from(&mut file, ParseOptions::new()).unwrap();
		file.rewind().unwrap();

		assert!(f.id3v2().is_none());
		assert!(f.text_chunks().is_none());
	}

	let mut file = temp_file!("tests/taglib/data/empty10ms.dff");

	// Strip ID3v2
	{
		let mut f = DffFile::read_from(&mut file, ParseOptions::new()).unwrap();
		file.rewind().unwrap();

		let mut id3v2 = Id3v2Tag::new();
		id3v2.set_artist(String::from("X"));
		f.set_id3v2(id3v2);

		let mut text_chunks = DffTextChunks::new();
		text_chunks.set_artist(String::from("X"));
		f.set_text_chunks(text_chunks);

		f.save_to(&mut file, WriteOptions::default()).unwrap();
	}
	file.rewind().unwrap();
	{
		let f = DffFile::read_from(&mut file, ParseOptions::new()).unwrap();
		file.rewind().unwrap();

		assert!(f.id3v2().is_some());
		assert!(f.text_chunks().is_some());
		TagType::Id3v2
			.remove_from(&mut file, WriteOptions::new())
			.unwrap();
	}
	file.rewind().unwrap();
	{
		let f = DffFile::read_from(&mut file, ParseOptions::new()).unwrap();
		file.rewind().unwrap();

		assert!(f.id3v2().is_none());
		assert!(f.text_chunks().is_some());
	}

	let mut file = temp_file!("tests/taglib/data/empty10ms.dff");

	// Strip DFF text chunks
	{
		let mut f = DffFile::read_from(&mut file, ParseOptions::new()).unwrap();
		file.rewind().unwrap();

		let mut id3v2 = Id3v2Tag::new();
		id3v2.set_artist(String::from("X"));
		f.set_id3v2(id3v2);

		let mut text_chunks = DffTextChunks::new();
		text_chunks.set_artist(String::from("X"));
		f.set_text_chunks(text_chunks);

		f.save_to(&mut file, WriteOptions::default()).unwrap();
	}
	file.rewind().unwrap();
	{
		let f = DffFile::read_from(&mut file, ParseOptions::new()).unwrap();
		file.rewind().unwrap();

		assert!(f.id3v2().is_some());
		assert!(f.text_chunks().is_some());
		TagType::DffText
			.remove_from(&mut file, WriteOptions::new())
			.unwrap();
	}
	file.rewind().unwrap();
	{
		let f = DffFile::read_from(&mut file, ParseOptions::new()).unwrap();
		file.rewind().unwrap();

		assert!(f.id3v2().is_some());
		assert!(f.text_chunks().is_none());
	}
}

#[test_log::test]
fn test_repeated_save() {
	let mut file = temp_file!("tests/taglib/data/empty10ms.dff");

	{
		let mut f = DffFile::read_from(&mut file, ParseOptions::new()).unwrap();
		file.rewind().unwrap();

		assert_eq!(file.len().unwrap(), 7186);
		assert_eq!(f.tag_types().count(), 0);

		let mut id3v2 = Id3v2Tag::new();
		id3v2.set_title(String::from("NEW TITLE"));
		f.set_id3v2(id3v2);
		f.save_to(&mut file, WriteOptions::default()).unwrap();
		file.rewind().unwrap();
		assert_eq!(f.id3v2().unwrap().title().as_deref(), Some("NEW TITLE"));

		f.id3v2_mut()
			.unwrap()
			.set_title(String::from("NEW TITLE 2"));
		f.save_to(&mut file, WriteOptions::default()).unwrap();
		file.rewind().unwrap();
		assert_eq!(f.id3v2().unwrap().title().as_deref(), Some("NEW TITLE 2"));

		assert_eq!(file.len().unwrap(), 8254);
		f.save_to(&mut file, WriteOptions::default()).unwrap();
		assert_eq!(file.len().unwrap(), 8254);
	}
	file.rewind().unwrap();
	{
		let f = DffFile::read_from(&mut file, ParseOptions::new()).unwrap();
		file.rewind().unwrap();

		assert_eq!(f.id3v2().unwrap().title().as_deref(), Some("NEW TITLE 2"));
		TagType::Id3v2
			.remove_from(&mut file, WriteOptions::new())
			.unwrap();
	}
}

#[test_log::test]
#[ignore = "TODO: Support ID3v2 chunks in PROP? Is this a common convention?"]
fn test_id3_in_prop() {}

#[test_log::test]
fn test_save_diin() {
	let mut file = temp_file!("tests/taglib/data/empty10ms.dff");

	{
		let mut f = DffFile::read_from(&mut file, ParseOptions::new()).unwrap();
		file.rewind().unwrap();

		assert!(f.id3v2().is_none());
		assert!(f.text_chunks().is_none());

		let mut text_chunks = DffTextChunks::new();
		text_chunks.set_artist(String::from("DIIN Artist"));
		text_chunks.set_title(String::from("DIIN Title"));
		text_chunks.set_album(String::from("not supported"));
		f.set_text_chunks(text_chunks);
		f.save_to(&mut file, WriteOptions::default()).unwrap();
	}
	file.rewind().unwrap();
	{
		let mut f = DffFile::read_from(&mut file, ParseOptions::new()).unwrap();
		file.rewind().unwrap();

		assert!(f.id3v2().is_none());
		assert!(f.text_chunks().is_some());

		assert_eq!(
			f.text_chunks().unwrap().artist().as_deref(),
			Some("DIIN Artist")
		);
		assert_eq!(
			f.text_chunks().unwrap().title().as_deref(),
			Some("DIIN Title")
		);
		assert_eq!(f.text_chunks().unwrap().album().as_deref(), None);
		assert_eq!(f.text_chunks().unwrap().comment().as_deref(), None);
		assert_eq!(f.text_chunks().unwrap().genre().as_deref(), None);
		assert_eq!(f.text_chunks().unwrap().date(), None);
		assert_eq!(f.text_chunks().unwrap().track(), None);

		assert_eq!(f.text_chunks().unwrap().len(), 2);

		f.text_chunks_mut().unwrap().remove_artist();
		f.text_chunks_mut().unwrap().remove_title();
		f.save_to(&mut file, WriteOptions::default()).unwrap();
	}
	file.rewind().unwrap();
	{
		let f = DffFile::read_from(&mut file, ParseOptions::new()).unwrap();
		file.rewind().unwrap();

		assert!(f.id3v2().is_none());
		assert!(f.text_chunks().is_none());
	}
}
