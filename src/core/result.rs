//! `ZunResult.hpp`

#[repr(i32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ZunResult {
    ZunSuccess = 0,
    ZunError = -1,
}

impl ZunResult {
    #[must_use]
    pub const fn is_success(self) -> bool {
        matches!(self, Self::ZunSuccess)
    }
    #[must_use]
    pub const fn is_error(self) -> bool {
        matches!(self, Self::ZunError)
    }
}

impl From<bool> for ZunResult {
    fn from(ok: bool) -> Self {
        if ok {
            Self::ZunSuccess
        } else {
            Self::ZunError
        }
    }
}
