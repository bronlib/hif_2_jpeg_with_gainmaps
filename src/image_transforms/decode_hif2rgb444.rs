use heic_decoder::{decode, ColorInfo};
use std::fs;
use crate::color_spaces::bt709_bt2020_xyz::{bt2020_yuv_to_rgb_wide16, bt709_yuv_to_rgb_wide16};
use crate::color_spaces::color_transform::{bt2020_to_bt709, bt709_to_bt2020 };
use crate::image_transforms::CreatedJpeg;
use crate::image_transforms::decode_gainmapped_jpg::DecodedJpeg;
use crate::image_transforms::filters::upsample_420;
use crate::image_transforms::filters::upsample_422;
use crate::transfer_functions::hlg::hlg_eotf_wide16;
use std::path::PathBuf;
use oxideav_pixfmt::transfer::bt1886_eotf;
use ultrahdr_core::ColorTransfer;
use zenjpeg::ultrahdr::{UhdrColorGamut, UhdrColorTransfer, UhdrPixelFormat};
use oxideav_pixfmt::transfer::{ bt1886_inverse_eotf};

use crate::transfer_functions::generic_transfer::apply_transfer;

use crate::transfer_functions::generic_transfer::{srgb_eotf, apply_transfer_vec};
use crate::transfer_functions::pq::pq_eotf_wide16;

use crate::color_spaces::raw_image_transforms::{raw_image_to_rgb, rgb_to_raw_image};


use crate::image_transforms::create_jpeg_from_2_files::rgba32f_to_rgb8;

pub (crate) fn decode_heif2img( name: &PathBuf)->Result<CreatedJpeg, String>{

    //this creates a raw image in bt.2020 linear domain
    let (width, height, r, g, b) = decode_heif2rgb_o_domain(name).unwrap();
    println!("width={width}, height={height}");
    let hdr = rgb_to_raw_image(width, height, &r, &g, &b,
                               UhdrPixelFormat::Rgba32F,
                              UhdrColorGamut::Bt2020,
                              UhdrColorTransfer::Linear).unwrap();

    //transfer to bt709
    let hdr709=bt2020_to_bt709(&hdr);
    //apply itu  ->e
    let mut sdr_e = apply_transfer(&hdr709, &bt1886_inverse_eotf);
    sdr_e.transfer = UhdrColorTransfer::Srgb;
    let sdr_8 = rgba32f_to_rgb8(&sdr_e);
    let mut final_jpeg = DecodedJpeg::default();
    final_jpeg.width = width as u32;
    final_jpeg.height = height  as u32;
    final_jpeg.has_gain_map = false;
    final_jpeg.gain_map = None;
    final_jpeg.metadata = None;
    final_jpeg.hdr_linear_bt2020 =  None;
    final_jpeg.rgb = sdr_8.data.clone();
   let preview = final_jpeg.create_dyn().unwrap();

    let jpeg_g = sdr_8.data;
    let jpeg  = jpeg_g.to_vec();

    Ok(CreatedJpeg{
        jpeg,
        preview,
})

}

pub(crate) fn decode_heif2yuv_e_domain(
    name: &PathBuf,
) -> Result<(Option<ColorInfo>, usize, usize, Vec<f32>, Vec<f32>, Vec<f32>), Box<dyn std::error::Error>> {
    let data = fs::read(&name)?;
    let image = decode(&data)?;

    let color_info = image.metadata.color_info;
    println!("color info: {:?}", color_info);

    let width = image.width as usize;
    let height = image.height as usize;
    let divider = if color_info==None
                        { 255.0f32
                        }else {
                          let info = color_info.as_ref().unwrap();
                          if info.full_range==true{
                              1023.0f32
                          }else{
                              255.0f32
                          }
                        };

    let y_norm = image
        .y
        .iter()
        .map(|v| *v as f32 / divider)
        .collect::<Vec<f32>>();
    let mut cb_norm = image
        .cb
        .iter()
        .map(|v| *v as f32 / divider)
        .collect::<Vec<f32>>();
    let mut cr_norm = image
        .cr
        .iter()
        .map(|v| *v as f32 / divider)
        .collect::<Vec<f32>>();

    cb_norm.iter_mut().for_each(|v| *v -= 0.5);
    cr_norm.iter_mut().for_each(|v| *v -= 0.5);

    let (cb_full, cr_full) = match image.chroma_format_idc {
        1 => (
            upsample_420(&cb_norm, width / 2, width, height),
            upsample_420(&cr_norm, width / 2, width, height),
        ),
        2 => (
            upsample_422(&cb_norm, width / 2, width, height),
            upsample_422(&cr_norm, width / 2, width, height),
        ),
        3 => (cb_norm.clone(), cr_norm.clone()),
        other => {
            panic!("Unsupported chroma format: {}", other);
        }
    };

    Ok((color_info, width, height, y_norm, cb_full, cr_full))
}

pub(crate) fn decode_heif2rgb_e_domain(
    name: &PathBuf,
) -> Result<(Option<ColorInfo>, usize, usize, Vec<f32>, Vec<f32>, Vec<f32>), Box<dyn std::error::Error>> {
    let (color_info, width, height, y, cb, cr) = decode_heif2yuv_e_domain(name)?;


    let (r, g, b) = if color_info==None
                                                    {bt709_yuv_to_rgb_wide16(&y, &cb, &cr)}
                                                  else
                                                    {
                                                        let info = color_info.as_ref().unwrap();
                                                        if info.color_primaries==1{
                                                            bt709_yuv_to_rgb_wide16(&y, &cb, &cr)
                                                        }else{
                                                           bt2020_yuv_to_rgb_wide16(&y, &cb, &cr)
                                                        }
                                                    };

    Ok((color_info, width, height, r, g, b))
}

pub(crate) fn decode_heif2rgb_o_domain(
    name: &PathBuf,
) -> Result<(usize, usize, Vec<f32>, Vec<f32>, Vec<f32>), Box<dyn std::error::Error>> {
    let (color_info, width, height, r, g, b) = decode_heif2rgb_e_domain(name)?;

    if color_info.is_none() {
        let sdr_709 = rgb_to_raw_image(
            width,
            height,
            &r,
            &g,
            &b,
            UhdrPixelFormat::Rgba32F,
            UhdrColorGamut::Bt709,
            UhdrColorTransfer::Srgb,
        )?;

        let mut sdr_e = apply_transfer(&sdr_709, &bt1886_eotf);
        sdr_e.transfer = ColorTransfer::Linear;
        let sdr2020 = bt709_to_bt2020(&sdr_e);
        let (r_ll, g_ll, b_ll) = raw_image_to_rgb(&sdr2020)?;

        Ok((width, height, r_ll, g_ll, b_ll))
    } else {
        let info = color_info.as_ref().unwrap();

        println!("Transfer characteristics: {:?}", info.transfer_characteristics);
        let  (r_ll, g_ll, b_ll) = match info.transfer_characteristics {
            13  =>{
                println!("transfer is sRGB");
                (
                    apply_transfer_vec(&r, &srgb_eotf),
                    apply_transfer_vec(&g, &srgb_eotf),
                    apply_transfer_vec(&b,  &srgb_eotf),
                )},
            16 => (
                pq_eotf_wide16(&r),
                pq_eotf_wide16(&g),
                pq_eotf_wide16(&b),
            ),
            18  =>{
                println!("Transfer is HLG")   ;(
                    hlg_eotf_wide16(&r),
                    hlg_eotf_wide16(&g),
                    hlg_eotf_wide16(&b),
                )},
            _ =>{
                println!("Applying 709 transfer as default");
                (
                    apply_transfer_vec(&r, &bt1886_eotf),
                    apply_transfer_vec(&g, &bt1886_eotf),
                    apply_transfer_vec(&b,  &bt1886_eotf),
                )
            } ,
            
        };

        if info.color_primaries != 9{
            println!("mappping to bt2020");
            let sdr_709 = rgb_to_raw_image(
                width,
                height,
                &r_ll,
                &g_ll,
                &b_ll,
                UhdrPixelFormat::Rgba32F,
                UhdrColorGamut::Bt709,
                UhdrColorTransfer::Linear,
            )?;
            let sdr2020 = bt709_to_bt2020(&sdr_709);
            let (r_ll, g_ll, b_ll) = raw_image_to_rgb(&sdr2020)?;
            Ok((width, height, r_ll, g_ll, b_ll))
        }else{
            Ok((width, height, r_ll, g_ll, b_ll))
        }
    }
}
