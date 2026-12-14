
pub mod create_jpeg_from_2_files;
pub mod create_jpeg_from_hdr;
pub mod create_png;
pub mod decode_hif;
pub mod decode_gainmapped_jpg;
pub mod decode_hif2rgb444;
pub mod encode_decode;
pub mod filters;
pub mod gain_mapping;
pub mod gainmap_jpeg_fix;
pub mod get_headroom;
pub mod simd_multiply;

use image::{DynamicImage};

pub struct CreatedJpeg{
    pub preview : DynamicImage,
    pub jpeg : Vec<u8>,
}
