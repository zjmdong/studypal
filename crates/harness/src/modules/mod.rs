//! Built-in module declarations, in a stable order for independent modules.
use crate::registry::module::Module;

pub mod memory;
pub mod tutor;

pub fn all() -> Vec<Module> {
    vec![tutor::module(), memory::module()]
}
