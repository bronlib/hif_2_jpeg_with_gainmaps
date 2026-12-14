use std::fs;
use std::path::Path;


use enough::{Stop, StopReason, Unstoppable};
use std::time::Instant;
use ultrahdr_core::{GainMapEncodingFormat, RawImage};
use zenjpeg::encoder::{ChromaSubsampling, EncoderConfig};
use zenjpeg::ultrahdr::{
    GainMapConfig, UhdrColorGamut, UhdrColorTransfer, UhdrPixelFormat, UhdrRawImage,
    encode_with_gainmap_format
};


//use super::create_png::create_pngu8;

use crate::color_spaces::color_transform::{bt2020_to_bt709, bt709_to_bt2020 };
use crate::image_transforms::gain_mapping::compute_mygainmap;
use crate::image_transforms::gainmap_jpeg_fix::{add_iso21496_to_xmp_ultrahdr, linear_bt2020_icc_profile};
use crate::transfer_functions::generic_transfer::apply_transfer;
use oxideav_pixfmt::transfer::{ bt1886_inverse_eotf};
use zenjpeg::decoder::{ Decoder};

use crate::image_transforms::CreatedJpeg;

struct MyStop {
    stop: bool,
}

impl Stop for MyStop {
    fn check(&self) -> Result<(), StopReason> {
        if self.stop {
            Err(StopReason::Cancelled)
        } else {
            Ok(())
        }
    }
}

fn get_pixels_rgb32f(file: &Path) -> UhdrRawImage {
    let jpeg_data = fs::read(file).unwrap();

    let decoded = Decoder::new().decode(&jpeg_data, Unstoppable).unwrap();

    let width = decoded.width;
    let height = decoded.height;

    let rgb: Vec<u8> = decoded.pixels_u8().expect("Expected 8-bit image").to_vec();

    let mut rgba_bytes = Vec::with_capacity(width as usize * height as usize * 16);

    for p in rgb.chunks_exact(3) {
        let r = p[0] as f32 / 255.0;
        let g = p[1] as f32 / 255.0;
        let b = p[2] as f32 / 255.0;
        let a = 1.0f32;

        rgba_bytes.extend_from_slice(&r.to_ne_bytes());
        rgba_bytes.extend_from_slice(&g.to_ne_bytes());
        rgba_bytes.extend_from_slice(&b.to_ne_bytes());
        rgba_bytes.extend_from_slice(&a.to_ne_bytes());
    }

    UhdrRawImage::from_data(
        width,
        height,
        UhdrPixelFormat::Rgba32F,
        UhdrColorGamut::Bt2020,
        UhdrColorTransfer::Linear,
        rgba_bytes,
    )
    .unwrap()
}


pub(crate) fn create_from_2_files(
    hdr_file: &Path,
    sdr_file: &Path,
) -> Result<CreatedJpeg, String> {
    println!(
        "create_from_2_file {:?}, {:?} ",
        hdr_file.to_str(), sdr_file.to_str()
    );

    let hdr = get_pixels_rgb32f(hdr_file);
    let sdr = get_pixels_rgb32f(sdr_file);

    create_from_2_raw(hdr, sdr)
}

pub(crate) fn create_from_2_raw(
    hdr: RawImage,
    sdr: RawImage,
) -> Result<CreatedJpeg, String> {
    let total_start = Instant::now();
   
    assert_eq!(sdr.gamut, UhdrColorGamut::Bt2020);
    /*
    Reduce the gammut so that the gainmap will include the
    information needed to restore the full 2020 gamut of the
    original picture
     */
    let sdr709=bt2020_to_bt709(&sdr);
    let sdr2020 = bt709_to_bt2020(&sdr709);

    let stop = MyStop { stop: false };

    let mut gainmap_config = GainMapConfig::default();
    gainmap_config.scale_factor = 1;
    gainmap_config.multi_channel = true;
    gainmap_config.gamma = 1.0;
    gainmap_config.min_boost = 0.0;
    gainmap_config.max_boost = 2.0;
    gainmap_config.base_offset = 1.0 / 64.0;
    gainmap_config.alternate_offset = 1.0 / 64.0;
    gainmap_config.base_hdr_headroom = 0.0;
    gainmap_config.alternate_hdr_headroom = 3.0;

    let (gainmap, metadata) = compute_mygainmap(&hdr, &sdr2020, &gainmap_config, &stop).unwrap();
    //stop.check();

    let sdr_709 = bt2020_to_bt709(&sdr2020);
    let sdr_e = apply_transfer(&sdr_709, &bt1886_inverse_eotf);
    let sdr_8 = rgba32f_to_rgb8(&sdr_e);

    // Layer 1: Reusable config
    let config = EncoderConfig::ycbcr(85, ChromaSubsampling::None).progressive(true);

    println!(" min log {:?}", metadata.gain_map_min);
    println!(" max log {:?}", metadata.gain_map_max);
    println!(" gamma {:?}", metadata.gamma);
    println!(" sdr offset {:?}", metadata.base_offset);
    println!(" base hdr headroom {:.2}", metadata.base_hdr_headroom);
    println!(" alternate offset {:.2}", metadata.alternate_hdr_headroom);
    println!(" min boost: {:?}", gainmap_config.min_boost);
    println!(" max boost: {:?}", gainmap_config.max_boost);

    // Step 3-6: Encode and assemble
    let sdr_jpeg = encode_with_gainmap_format(
        &sdr_8,
        &gainmap,
        &metadata,
        &config,
        95.0,
        GainMapEncodingFormat::Xmp,
        &stop,
    )
    .unwrap();

    // Keep XMP as the encoder format for browser compatibility, then add the
    // standards-based ISO 21496-1 APP2 blocks using the exact same metadata.
    let alternate_space_icc = linear_bt2020_icc_profile();
    let jpeg = add_iso21496_to_xmp_ultrahdr(&sdr_jpeg, &metadata, &alternate_space_icc)?;

    let raw: RawImage = sdr_8;

    let rgb = image::RgbImage::from_raw(raw.width, raw.height, raw.data)
        .ok_or_else(|| {
            image::ImageError::Parameter(image::error::ParameterError::from_kind(
                image::error::ParameterErrorKind::DimensionMismatch,
            ))
        }).unwrap();
    
    let preview =  image::DynamicImage::ImageRgb8(rgb);
   
    let total = total_start.elapsed();
    println!("Total pipeline time: {:.3?}", total);
    
    Ok(CreatedJpeg{
        jpeg,
        preview,
    })
/*
    let rgb = gainmap.data;
    let width = gainmap.width;
    let height = gainmap.height;
    let pixels = rgb.len() / 3;
    let mut r = Vec::with_capacity(pixels);
    let mut g = Vec::with_capacity(pixels);
    let mut b = Vec::with_capacity(pixels);

    for chunk in rgb.chunks_exact(3) {
        r.push(chunk[0]);
        g.push(chunk[1]);
        b.push(chunk[2]);
    }
    create_pngu8(
        "gainmapmy_h2.png",
        width as usize,
        height as usize,
        &r,
        &g,
        &b,
    )
    .unwrap();

    
    Ok(()
    
 */
}

/// Pack f32 RGB → RGBA32F → Vec<u8> (for ultrahdr-rs 0.3.5)
fn pack_rgba32f_bytes(r: &[f32], g: &[f32], b: &[f32]) -> Vec<u8> {
    let n = r.len();
    let mut out = Vec::with_capacity(n * 16);

    for i in 0..n {
        out.extend_from_slice(&r[i].to_le_bytes());
        out.extend_from_slice(&g[i].to_le_bytes());
        out.extend_from_slice(&b[i].to_le_bytes());
        out.extend_from_slice(&1.0f32.to_le_bytes()); // alpha
    }

    out
}

pub(crate) fn encodemy_zen(
    width: usize,
    height: usize,
    r_hdr: &[f32],
    g_hdr: &[f32],
    b_hdr: &[f32],
    r_sdr: &[f32],
    g_sdr: &[f32],
    b_sdr: &[f32],
) -> Result<CreatedJpeg, String>{
    
    let hdr_vec = pack_rgba32f_bytes(r_hdr, g_hdr, b_hdr);
    let sdr_vec = pack_rgba32f_bytes(r_sdr, g_sdr, b_sdr);

    let widthu: u32 = width as u32;
    let heightu = height as u32;

    let hdr = UhdrRawImage::from_data(
        widthu,
        heightu,
        UhdrPixelFormat::Rgba32F,
        UhdrColorGamut::Bt2020,
        UhdrColorTransfer::Linear,
        hdr_vec,
    )
    .unwrap();

    let sdr = UhdrRawImage::from_data(
        widthu,
        heightu,
        UhdrPixelFormat::Rgba32F,
        UhdrColorGamut::Bt2020,
        UhdrColorTransfer::Linear,
        sdr_vec,
    )
    .unwrap();

    create_from_2_raw(hdr, sdr)
}

pub(crate) fn rgba32f_to_rgb8(image: &RawImage) -> RawImage {
    assert_eq!(image.format, UhdrPixelFormat::Rgba32F);

    let mut data = Vec::with_capacity(image.width as usize * image.height as usize * 3);

    for pixel in image.data.chunks_exact(16) {
        let r = f32::from_ne_bytes(pixel[0..4].try_into().unwrap());
        let g = f32::from_ne_bytes(pixel[4..8].try_into().unwrap());
        let b = f32::from_ne_bytes(pixel[8..12].try_into().unwrap());

        data.push((r.clamp(0.0, 1.0) * 255.0 + 0.5) as u8);
        data.push((g.clamp(0.0, 1.0) * 255.0 + 0.5) as u8);
        data.push((b.clamp(0.0, 1.0) * 255.0 + 0.5) as u8);
    }

    RawImage::from_data(
        image.width,
        image.height,
        UhdrPixelFormat::Rgb8,
        image.gamut,
        image.transfer,
        data,
    )
    .unwrap()
}
