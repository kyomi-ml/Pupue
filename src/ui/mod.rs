//! Static Russian UI vocabulary retained from the original interface.
//! The compact native panel uses these labels directly where practical.

pub mod ru_data;

/// Look up an original Russian title by its English key.
pub fn title(english: &str) -> Option<&'static str> {
    ru_data::TITLES
        .iter()
        .find(|(key, _)| *key == english)
        .map(|(_, value)| *value)
}
