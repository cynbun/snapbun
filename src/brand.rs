//! The program's name and identity. Renaming the app means changing these
//! constants plus `name` (and `[[bin]]`, if added) in Cargo.toml. Nothing else
//! in the code spells the name out.

/// Display name, used in window titles, the tray tooltip and help text.
pub const NAME: &str = "Snapbun";

/// Command name, also used for config/data folder names and file names.
pub const BIN: &str = "snapbun";

/// Reverse-domain parts for the OS config dirs (`directories` crate).
pub const QUALIFIER: &str = "nl";
pub const ORG: &str = "cynbun";

/// One-line description for `--help` and the README.
pub const TAGLINE: &str = "Quick screenshots, scribbles and colour picks.";

/// Prefix for saved screenshot files.
pub const FILE_PREFIX: &str = "snapbun";

/// GitHub repo ("owner/name") that update checks look at for new releases.
pub const REPO: &str = "cynbun/snapbun";
