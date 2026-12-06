//! Loads the shared vector files in `conformance/vectors/json/`.

#![allow(dead_code)]

use serde::Deserialize;

#[derive(Deserialize, Debug)]
pub struct VectorFile {
    pub version: u32,
    pub cases: Vec<Case>,
}

#[derive(Deserialize, Debug)]
pub struct Case {
    pub name: String,
    pub text: Option<String>,
    pub hex: Option<String>,
    pub accept: bool,
    pub canonical: Option<String>,
}

pub fn path(file: &str) -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../conformance/vectors/json")
        .join(file)
}

pub fn raw(file: &str) -> String {
    std::fs::read_to_string(path(file)).unwrap_or_else(|e| panic!("reading {file}: {e}"))
}

pub fn load(file: &str) -> VectorFile {
    let f: VectorFile =
        serde_json::from_str(&raw(file)).unwrap_or_else(|e| panic!("decoding {file}: {e}"));
    assert_eq!(f.version, 1, "{file}: version");
    f
}

impl Case {
    /// Runs the case through the entry point it is meant for.
    pub fn parse(&self) -> Result<serde_json::Value, bkbus_json::JsonError> {
        match (&self.text, &self.hex) {
            (Some(t), None) => bkbus_json::parse(t),
            (None, Some(h)) => bkbus_json::parse_bytes(&hex::decode(h).expect("hex")),
            _ => panic!("case {}: exactly one of text and hex", self.name),
        }
    }
}
