use std::alloc::{Layout, alloc, dealloc};
use std::fs;
use std::path::Path;
use std::ptr::NonNull;

/// 32-byte aligned owned byte buffer for GGUF weights.
/// Safe to drop when an engine or adapter is unloaded or hot-reloaded.
pub struct AlignedBytes {
    ptr: NonNull<u8>,
    len: usize,
    layout: Layout,
}

unsafe impl Send for AlignedBytes {}
unsafe impl Sync for AlignedBytes {}

impl AlignedBytes {
    const ALIGN: usize = 32;

    pub fn from_file(path: &Path) -> Result<Self, String> {
        let data =
            fs::read(path).map_err(|e| format!("failed to read {}: {e}", path.display()))?;
        Self::from_slice(&data)
    }

    pub fn from_slice(data: &[u8]) -> Result<Self, String> {
        let alloc_size = data.len().max(1);
        let layout = Layout::from_size_align(alloc_size, Self::ALIGN)
            .map_err(|e| format!("invalid allocation layout: {e}"))?;
        let raw = unsafe { alloc(layout) };
        let ptr = NonNull::new(raw)
            .ok_or_else(|| format!("out of memory allocating {alloc_size} bytes"))?;
        if !data.is_empty() {
            unsafe {
                std::ptr::copy_nonoverlapping(data.as_ptr(), ptr.as_ptr(), data.len());
            }
        }
        Ok(Self {
            ptr,
            len: data.len(),
            layout,
        })
    }

    /// # Safety
    /// Caller must guarantee that any borrowed references derived from this slice
    /// are dropped BEFORE this `AlignedBytes` is dropped.
    pub unsafe fn as_static_slice(&self) -> &'static [u8] {
        unsafe { std::slice::from_raw_parts(self.ptr.as_ptr(), self.len) }
    }
}

impl Drop for AlignedBytes {
    fn drop(&mut self) {
        unsafe {
            dealloc(self.ptr.as_ptr(), self.layout);
        }
    }
}
