use serde::{Deserialize, Serialize};

/// Fields a newer Prime wrote that this build doesn't know, such as a beta's settings. They're
/// kept and written back as they were, so going back a version loses nothing. `Debug` shows only
/// their names, since a newer build may keep tokens in them.
#[derive(Clone, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct UnknownFields(serde_json::Map<String, serde_json::Value>);

impl std::fmt::Debug for UnknownFields {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_set().entries(self.0.keys()).finish()
    }
}

#[cfg(any(test, feature = "test-support"))]
impl UnknownFields {
    /// The names kept, for tests in other crates.
    pub fn keys(&self) -> impl Iterator<Item = &String> {
        self.0.keys()
    }
}
