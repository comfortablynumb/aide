//! Where a program spends its time: runs a configuration under a
//! profiler and turns what it says into a tree of calls. Go programs are
//! measured by Go's own profiler, others by what the system has.

mod apple;
mod model;
mod perf;
mod plan;
mod pprof;
mod sampler;
#[cfg(all(windows, target_arch = "x86_64"))]
mod windows;

pub use apple::parse_sample;
pub use model::{Function, Hot, Node, Profile, Recorder};
pub use perf::parse_perf;
pub use plan::{plan, Method, Plan};
pub use pprof::parse_pprof;
pub use sampler::{system_sampler, Sampler};
