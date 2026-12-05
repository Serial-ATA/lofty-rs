#![allow(missing_docs)]
#![no_main]

#[path = "../common.rs"]
mod common;

use std::io::Cursor;

use libfuzzer_sys::fuzz_target;
use lofty::probe::Probe;

fuzz_target!(
	init: {
		if let Err(e) = common::init_corpus_dir("probe_read", lofty::file::EXTENSIONS) {
			eprintln!("{e}");
			return 1;
		}
	},
	|data: Vec<u8>| {
		if let Ok(probe) = Probe::new(&mut Cursor::new(data)).guess_file_type() {
			let _ = probe.read();
		}
	}
);
