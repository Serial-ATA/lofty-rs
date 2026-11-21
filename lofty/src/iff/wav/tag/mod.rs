pub(super) mod error;
pub(super) mod read;
mod write;

use crate::config::{WriteOptions, global_options};
use crate::error::{FileEncodingError, TagEncodingError};
use crate::iff::chunk::valid_fourcc;
use crate::iff::wav::tag::error::RiffInfoListEncodingError;
use crate::io::VerifiedFile;
use crate::tag::items::Timestamp;
use crate::tag::items::popularimeter::Popularimeter;
use crate::tag::{
	Accessor, CompanionTag, ItemKey, ItemValue, MergeTag, SplitTag, Tag, TagExt, TagItem, TagRef,
	TagRefExt, TagType, TagWriteExt, try_parse_timestamp,
};
use crate::util::io::FileLike;

use std::borrow::Cow;
use std::io::Write;

use lofty_attr::tag;

macro_rules! impl_accessor {
	($($name:ident => $key:literal;)+) => {
		paste::paste! {
			$(
				fn $name(&self) -> Option<Cow<'_, str>> {
					self.get($key).map(Cow::Borrowed)
				}

				fn [<set_ $name>](&mut self, value: String) {
					self.insert(String::from($key), value)
				}

				fn [<remove_ $name>](&mut self) {
					let _ = self.remove($key);
				}
			)+
		}
	}
}

/// ## Conversions
///
/// ### To `Tag`
///
/// All items without an [`ItemKey`] mapping will be discarded.
///
/// ### From `Tag`
///
/// #### Items
///
/// When converting a [`TagItem`], the only conditions are that:
///
/// * It has an [`ItemKey`] mapping
/// * It has a value of [`ItemValue::Text`](crate::ItemValue::Text) or [`ItemValue::Locator`](crate::ItemValue::Locator)
///
/// #### Pictures
///
/// Pictures will be discarded, as they aren't supported in this format.
#[derive(Default, Debug, PartialEq, Eq, Clone)]
#[tag(
	description = "A RIFF INFO LIST",
	tag_type = RiffInfo,
	supported_formats(Wav)
)]
pub struct RiffInfoList {
	/// A collection of chunk-value pairs
	pub(crate) items: Vec<(String, String)>,
}

impl RiffInfoList {
	/// Create a new empty `RIFFInfoList`
	///
	/// # Examples
	///
	/// ```rust
	/// use lofty::iff::wav::RiffInfoList;
	/// use lofty::tag::TagExt;
	///
	/// let riff_info_tag = RiffInfoList::new();
	/// assert!(riff_info_tag.is_empty());
	/// ```
	pub fn new() -> Self {
		Self::default()
	}

	/// Get an item by key
	pub fn get(&self, key: &str) -> Option<&str> {
		self.items
			.iter()
			.find(|(k, _)| k == key)
			.map(|(_, v)| v.as_str())
	}

	/// Insert an item
	///
	/// NOTE: This will do nothing if `key` is invalid
	///
	/// This will case-insensitively replace any item with the same key
	pub fn insert(&mut self, key: String, value: String) {
		let Ok(fourcc) = key.as_bytes().try_into() else {
			return;
		};

		if valid_fourcc(fourcc) {
			self.items
				.iter()
				.position(|(k, _)| k.eq_ignore_ascii_case(key.as_str()))
				.map(|p| self.items.remove(p));
			self.items.push((key, value))
		}
	}

	/// Remove an item by key
	///
	/// This will case-insensitively remove an item with the key, returning it
	/// if it exists.
	pub fn remove(&mut self, key: &str) -> Option<String> {
		if let Some((_, value)) = self
			.items
			.iter()
			.position(|(k, _)| k.eq_ignore_ascii_case(key))
			.map(|p| self.items.remove(p))
		{
			return Some(value);
		}

		None
	}
}

impl Accessor for RiffInfoList {
	impl_accessor!(
		artist  => "IART";
		title   => "INAM";
		album   => "IPRD";
		genre   => "IGNR";
		comment => "ICMT";
	);

	fn track(&self) -> Option<u32> {
		if let Some(item) = self.get("IPRT") {
			return item.parse::<u32>().ok();
		}

		None
	}

	fn set_track(&mut self, value: u32) {
		self.insert(String::from("IPRT"), value.to_string());
	}

	fn remove_track(&mut self) {
		self.remove("IPRT");
	}

	fn track_total(&self) -> Option<u32> {
		if let Some(item) = self.get("IFRM") {
			return item.parse::<u32>().ok();
		}

		None
	}

	fn set_track_total(&mut self, value: u32) {
		self.insert(String::from("IFRM"), value.to_string());
	}

	fn remove_track_total(&mut self) {
		self.remove("IFRM");
	}

	fn date(&self) -> Option<Timestamp> {
		if let Some(item) = self.get("ICRD") {
			return try_parse_timestamp(item);
		}

		None
	}

	fn set_date(&mut self, value: Timestamp) {
		self.insert(String::from("ICRD"), value.to_string());
	}

	fn remove_date(&mut self) {
		let _ = self.remove("ICRD");
	}
}

impl IntoIterator for RiffInfoList {
	type Item = (String, String);
	type IntoIter = std::vec::IntoIter<Self::Item>;

	fn into_iter(self) -> Self::IntoIter {
		self.items.into_iter()
	}
}

impl<'a> IntoIterator for &'a RiffInfoList {
	type Item = &'a (String, String);
	type IntoIter = std::slice::Iter<'a, (String, String)>;

	fn into_iter(self) -> Self::IntoIter {
		self.items.iter()
	}
}

impl TagExt for RiffInfoList {
	type RefKey<'a> = &'a str;

	#[inline]
	fn tag_type(&self) -> TagType {
		TagType::RiffInfo
	}

	fn len(&self) -> usize {
		self.items.len()
	}

	fn contains<'a>(&'a self, key: Self::RefKey<'a>) -> bool {
		self.items
			.iter()
			.any(|(item_key, _)| item_key.eq_ignore_ascii_case(key))
	}

	fn is_empty(&self) -> bool {
		self.items.is_empty()
	}

	fn dump_to<W: Write>(
		&self,
		writer: &mut W,
		write_options: WriteOptions,
	) -> std::result::Result<(), TagEncodingError> {
		RIFFInfoListRef::new(
			self.items
				.iter()
				.map(|(k, v)| (k.as_str(), Cow::Borrowed(v.as_str()))),
		)
		.dump_to(writer, write_options)
	}

	fn clear(&mut self) {
		self.items.clear();
	}
}

impl TagWriteExt for RiffInfoList {
	fn save_to<F>(
		&self,
		file: VerifiedFile<'_, F>,
		write_options: WriteOptions,
	) -> std::result::Result<(), FileEncodingError>
	where
		F: FileLike,
	{
		RIFFInfoListRef::new(
			self.items
				.iter()
				.map(|(k, v)| (k.as_str(), Cow::Borrowed(v.as_str()))),
		)
		.write_to(file, write_options)
	}
}

#[derive(Debug, Clone, Default)]
pub struct SplitTagRemainder(RiffInfoList);

impl SplitTag for RiffInfoList {
	type Remainder = SplitTagRemainder;

	fn split_tag(mut self) -> (Self::Remainder, Tag) {
		let mut tag = Tag::new(TagType::RiffInfo);

		self.items.retain_mut(|(k, v)| {
			let Some(item_key) = ItemKey::from_key(TagType::RiffInfo, k) else {
				return true; // Item retained
			};

			tag.items.push(TagItem::new(
				item_key,
				ItemValue::Text(v.trim_matches('\0').to_string()),
			));

			false // Item consumed
		});

		(SplitTagRemainder(self), tag)
	}
}

impl MergeTag for SplitTagRemainder {
	type Merged = RiffInfoList;

	fn merge_tag(self, tag: Tag) -> Self::Merged {
		let Self(mut merged) = self;

		for item in tag.items {
			if let ItemValue::Text(val) | ItemValue::Locator(val) = item.item_value
				&& let Some(key) = item.item_key.map_key(TagType::RiffInfo)
			{
				merged.items.push((key.to_string(), val))
			}
		}

		merged
	}
}

impl From<RiffInfoList> for Tag {
	fn from(input: RiffInfoList) -> Self {
		let (remainder, mut tag) = input.split_tag();

		if unsafe { global_options().preserve_format_specific_items } && !remainder.0.is_empty() {
			tag.companion_tag = Some(CompanionTag::RiffInfo(remainder.0));
		}

		tag
	}
}

impl From<Tag> for RiffInfoList {
	fn from(mut input: Tag) -> Self {
		if unsafe { global_options().preserve_format_specific_items }
			&& let Some(companion) = input.companion_tag.take().and_then(CompanionTag::riff_info)
		{
			return SplitTagRemainder(companion).merge_tag(input);
		}

		SplitTagRemainder::default().merge_tag(input)
	}
}

impl TagRefExt for RiffInfoList {
	fn as_tag_ref(tag: &Tag) -> impl TagRef {
		let items = tag
			.items
			.iter()
			.filter_map(|i| {
				let (ItemValue::Text(val) | ItemValue::Locator(val)) = i.value() else {
					return None;
				};

				let Some(key) = i.key().map_key(TagType::RiffInfo) else {
					log::debug!("No mapping exists for item key `{:?}`, discarding", i.key());
					return None;
				};

				// Special case for generic popularimeters
				if i.key() == ItemKey::Popularimeter {
					let Ok(popm) = Popularimeter::from_str(val) else {
						log::warn!("Failed to parse popularimeter during tag merge, skipping");
						return None;
					};

					return Some((
						key,
						Cow::Owned(popm.mapped_value(TagType::RiffInfo).to_string()),
					));
				}

				Some((key, Cow::Borrowed(val.as_str())))
			})
			.chain(
				tag.companion_tag
					.as_ref()
					.and_then(CompanionTag::riff_info_ref)
					.map_or(&[][..], |tag| tag.items.as_slice())
					.iter()
					.map(|(k, v)| (k.as_str(), Cow::Borrowed(v.as_str()))),
			);

		RIFFInfoListRef { items }
	}
}

pub(crate) struct RIFFInfoListRef<'a, I>
where
	I: Iterator<Item = (&'a str, Cow<'a, str>)>,
{
	pub(crate) items: I,
}

impl<'a, I> RIFFInfoListRef<'a, I>
where
	I: Iterator<Item = (&'a str, Cow<'a, str>)>,
{
	pub(crate) fn new(items: I) -> RIFFInfoListRef<'a, I> {
		RIFFInfoListRef { items }
	}
}

impl<'a, I> TagRef for RIFFInfoListRef<'a, I>
where
	I: Iterator<Item = (&'a str, Cow<'a, str>)>,
{
	type EncodingError = RiffInfoListEncodingError;

	fn write_to<F>(
		&mut self,
		file: VerifiedFile<'_, F>,
		write_options: WriteOptions,
	) -> Result<(), FileEncodingError>
	where
		F: FileLike,
	{
		write::write_riff_info(file, self, write_options)
	}

	fn encode(&mut self, _write_options: WriteOptions) -> Result<Vec<u8>, Self::EncodingError> {
		let mut temp = Vec::new();
		write::create_riff_info(&mut self.items, &mut temp)?;

		Ok(temp)
	}
}

#[cfg(test)]
mod tests {
	use crate::config::{ParsingMode, WriteOptions};
	use crate::iff::chunk::Chunks32;
	use crate::iff::wav::RiffInfoList;
	use crate::prelude::*;
	use crate::tag::{Tag, TagType};

	use byteorder::LittleEndian;

	use std::io::Cursor;

	#[test_log::test]
	fn parse_riff_info() {
		let mut expected_tag = RiffInfoList::default();

		expected_tag.insert(String::from("IART"), String::from("Bar artist"));
		expected_tag.insert(String::from("ICMT"), String::from("Qux comment"));
		expected_tag.insert(String::from("ICRD"), String::from("1984"));
		expected_tag.insert(String::from("INAM"), String::from("Foo title"));
		expected_tag.insert(String::from("IPRD"), String::from("Baz album"));
		expected_tag.insert(String::from("IPRT"), String::from("1"));

		let tag = crate::tag::utils::test_utils::read_path("tests/tags/assets/test.riff");
		let mut parsed_tag = RiffInfoList::default();

		super::read::parse_riff_info(
			&mut Chunks32::<_, LittleEndian>::new(&mut Cursor::new(&tag[..]), tag.len() as u64),
			&mut parsed_tag,
			ParsingMode::Strict,
		)
		.unwrap();

		assert_eq!(expected_tag, parsed_tag);
	}

	#[test_log::test]
	fn riff_info_re_read() {
		let tag = crate::tag::utils::test_utils::read_path("tests/tags/assets/test.riff");
		let mut parsed_tag = RiffInfoList::default();

		super::read::parse_riff_info(
			&mut Chunks32::<_, LittleEndian>::new(&mut Cursor::new(&tag[..]), tag.len() as u64),
			&mut parsed_tag,
			ParsingMode::Strict,
		)
		.unwrap();

		let mut writer = Vec::new();
		parsed_tag
			.dump_to(&mut writer, WriteOptions::default())
			.unwrap();

		let mut temp_parsed_tag = RiffInfoList::default();

		// Remove the LIST....INFO from the tag
		super::read::parse_riff_info(
			&mut Chunks32::<_, LittleEndian>::new(
				&mut Cursor::new(&writer[12..]),
				tag.len() as u64,
			),
			&mut temp_parsed_tag,
			ParsingMode::Strict,
		)
		.unwrap();

		assert_eq!(parsed_tag, temp_parsed_tag);
	}

	#[test_log::test]
	fn riff_info_to_tag() {
		let tag_bytes = crate::tag::utils::test_utils::read_path("tests/tags/assets/test.riff");

		let mut reader = std::io::Cursor::new(&tag_bytes[..]);
		let mut riff_info = RiffInfoList::default();

		super::read::parse_riff_info(
			&mut Chunks32::<_, LittleEndian>::new(&mut reader, tag_bytes.len() as u64),
			&mut riff_info,
			ParsingMode::Strict,
		)
		.unwrap();

		let tag: Tag = riff_info.into();

		crate::tag::utils::test_utils::verify_tag(&tag, true, false);
	}

	#[test_log::test]
	fn tag_to_riff_info() {
		let tag = crate::tag::utils::test_utils::create_tag(TagType::RiffInfo);

		let riff_info: RiffInfoList = tag.into();

		assert_eq!(riff_info.get("INAM"), Some("Foo title"));
		assert_eq!(riff_info.get("IART"), Some("Bar artist"));
		assert_eq!(riff_info.get("IPRD"), Some("Baz album"));
		assert_eq!(riff_info.get("ICMT"), Some("Qux comment"));
		assert_eq!(riff_info.get("IPRT"), Some("1"));
	}

	#[test_log::test]
	fn companion_tag_roundtrip() {
		let mut riff_info = RiffInfoList::new();
		riff_info.set_artist(String::from("Foo artist"));
		riff_info.insert(
			String::from("WHAT"),
			String::from("Something format-specific"),
		);
		assert_eq!(riff_info.len(), 2);

		let tag: Tag = riff_info.into();
		assert_eq!(tag.artist().as_deref(), Some("Foo artist"));
		assert_eq!(tag.len(), 1, "should hide the format-specific item");

		let riff_info: RiffInfoList = tag.into();
		assert_eq!(riff_info.len(), 2);
		assert_eq!(riff_info.get("WHAT"), Some("Something format-specific"));
	}
}
