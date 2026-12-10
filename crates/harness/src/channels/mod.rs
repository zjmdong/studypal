//! Input and output channels the runtime calls every turn (harness.md §6.4). The model
//! does not see them: they are neither tools nor capabilities.

pub mod endpoint;
pub mod listen;
pub mod output;
pub mod scene;
pub mod speech;
