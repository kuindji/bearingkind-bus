//! The restricted JSON Schema 2020-12 subset of §6.4 (as amended by 0004):
//! the `bundle:` resource map, registration checks, metered validation
//! (§11.5 step 9), schema hashes (§6.5) and view schemas.

mod check;
mod compile;
mod decimal;
mod error;
mod hash;
mod keywords;
mod program;
mod re2;
mod resource;
mod uri;
mod validate;
mod view;

pub use compile::{CompiledSchema, RootKind, compile};
pub use error::SchemaError;
pub use resource::ResourceMap;
pub use validate::{StepMeter, ValidationError};
