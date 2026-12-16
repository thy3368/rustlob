use super::{HardwareError, HardwareStats};
pub struct HardwareProbe {
    _private: (),
}
impl HardwareProbe {
    pub fn open() -> Result<Self, HardwareError> {
        Err(HardwareError::Unsupported)
    }
    pub fn measure<T>(
        &mut self,
        _: impl FnOnce() -> T,
    ) -> Result<(T, HardwareStats), HardwareError> {
        Err(HardwareError::Unsupported)
    }
}
