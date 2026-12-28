// Built by the distributor. The CLI fills this private read-only data slot
// before publishing an executable. There is no runtime file lookup.
#![forbid(unsafe_code)]
#[allow(dead_code)]
mod image_codec;
use image_codec::MARKER;

const CAP: usize = include!(concat!(env!("KSCRIPT_SLOT"), ".rs"));
#[used]
static SLOT: [u8; CAP + 4] = {
    let mut bytes = [0; CAP + 4];
    let mut i = 0;
    while i < MARKER.len() {
        bytes[i] = MARKER[i];
        i += 1;
    }
    bytes
};

fn main() {
    let data = std::hint::black_box(&SLOT);
    let length = u32::from_le_bytes(data[..4].try_into().unwrap()) as usize;
    let Some(bytes) = data[4..].get(..length) else {
        eprintln!("KS_IMAGE");
        std::process::exit(3)
    };
    #[cfg(scalar)]
    ks_image::print_scalars(bytes);
    #[cfg(copy)]
    ks_image::copy(bytes);
    #[cfg(not(any(scalar, copy)))]
    ks_image::start(bytes, &data[4 + length..]);
}
