//! What the standard library cannot ask of Windows: random bytes, and how far
//! the clock is ahead of UTC.
#[cfg(windows)]
mod windows {
    use std::ffi::{c_long, c_void};

    /// `TIME_ZONE_INFORMATION`: the three differences and what lies between.
    #[repr(C)]
    #[derive(Default)]
    struct Zone {
        bias: c_long,
        usual_name: [u16; 32],
        usual_date: [u16; 8],
        usual: c_long,
        summer_name: [u16; 32],
        summer_date: [u16; 8],
        summer: c_long,
    }

    const PREFERRED: u32 = 2;

    #[link(name = "bcrypt")]
    unsafe extern "system" {
        fn BCryptGenRandom(source: *mut c_void, bytes: *mut u8, size: u32, flags: u32) -> i32;
    }
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetTimeZoneInformation(zone: *mut Zone) -> u32;
    }

    /// Fills `bytes`, or says that the system gave none.
    pub fn random(bytes: &mut [u8]) -> bool {
        let Ok(size) = u32::try_from(bytes.len()) else {
            return false;
        };
        // SAFETY: the system writes `size` bytes, which `bytes` has room for.
        // Without a source it takes the one flag that names its own.
        let status =
            unsafe { BCryptGenRandom(std::ptr::null_mut(), bytes.as_mut_ptr(), size, PREFERRED) };
        status >= 0
    }

    /// Minutes ahead of UTC now.
    pub fn ahead() -> Option<i16> {
        let mut zone = Zone::default();
        // SAFETY: `Zone` has the size and the layout that the call writes.
        let now = unsafe { GetTimeZoneInformation(&mut zone) };
        let own = match now {
            0 => 0,
            1 => zone.usual,
            2 => zone.summer,
            _ => return None,
        };
        i16::try_from(-(zone.bias + own)).ok()
    }
}
#[cfg(windows)]
pub use windows::{ahead, random};
