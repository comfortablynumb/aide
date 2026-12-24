//! AIDE's own way to look at a running program, where the system has no
//! tool for it.

use crate::model::Profile;

/// Looks at a program again and again until it ends.
pub trait Sampler: Send + Sync {
    fn watch(&self, pid: u32) -> Result<Profile, String>;
}

/// The sampler of this system, where there is one.
pub fn system_sampler() -> Option<Box<dyn Sampler>> {
    #[cfg(all(windows, target_arch = "x86_64"))]
    {
        Some(Box::new(crate::windows::WindowsSampler))
    }

    #[cfg(not(all(windows, target_arch = "x86_64")))]
    {
        None
    }
}
