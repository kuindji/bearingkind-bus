//! The restricted JSON Schema 2020-12 subset of §6.4 (as amended by 0004):
//! the `bundle:` resource map, registration checks, metered validation
//! (§11.5 step 9), schema hashes (§6.5) and view schemas.

mod error;
mod resource;
#[allow(dead_code)] // used by compile from Task 2 on
mod uri;

pub use error::SchemaError;
pub use resource::ResourceMap;
