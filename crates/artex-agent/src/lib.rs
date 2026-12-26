pub mod prompts;
pub mod toolset;

pub use prompts::{AgentRoleSpec, builtin_roles, render_template};
pub use toolset::register_dual_graph_tools;
