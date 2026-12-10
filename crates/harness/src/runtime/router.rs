use crate::registry::capability::{CapabilityManifest, Entry, Kind};

/// An explicit entry identifies its capability even when another is active.
pub enum Target<'a> {
    Capability(&'a str),
    Command(&'a str),
    Button { page: &'a str, label: &'a str },
}

pub fn route<'a>(
    capabilities: impl IntoIterator<Item = &'a CapabilityManifest>,
    target: Option<Target<'_>>,
    current: Option<&str>,
    kind: Kind,
) -> Option<&'a CapabilityManifest> {
    capabilities.into_iter().find(|cap| match &target {
        Some(Target::Capability(id)) => cap.id == *id,
        Some(Target::Command(name)) => cap
            .entries
            .iter()
            .any(|e| matches!(e, Entry::Command(cmd) if cmd == name)),
        Some(Target::Button { page, label }) => cap
            .entries
            .iter()
            .any(|e| matches!(e, Entry::Button(p, l) if p == page && l == label)),
        None => match current {
            Some(id) => cap.id == id,
            None => cap.entries.contains(&Entry::Default(kind)),
        },
    })
}
