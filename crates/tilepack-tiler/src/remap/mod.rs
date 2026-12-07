//! Equirectangular panorama to cube-face remapping.

pub mod coords;
pub mod kernel;

#[cfg(feature = "convert")]
use rayon::prelude::*;
#[cfg(feature = "convert")]
use tilepack::layout::Face;

#[cfg(feature = "convert")]
use crate::slab::RgbSlab;
#[cfg(feature = "convert")]
use coords::{face_row_coords, plane_coords};
#[cfg(feature = "convert")]
use kernel::{face_row_coords_simd, sample_row};
#[cfg(feature = "convert")]
use tilepack::Projection;

/// Bilinear sample of an equirectangular image. Longitude wraps at the seam;
/// latitude clamps at the poles.
#[cfg(feature = "convert")]
#[inline]
fn sample_bilinear(eq: &RgbSlab, sx: f32, sy: f32) -> [u8; 3] {
    let w = eq.w as i64;
    let h = eq.h as i64;

    let x0f = sx.floor();
    let y0f = sy.floor();
    let fx = sx - x0f;
    let fy = sy - y0f;
    let x0 = x0f as i64;
    let y0 = y0f as i64;

    let xa = x0.rem_euclid(w) as u32;
    let xb = (x0 + 1).rem_euclid(w) as u32;
    let ya = y0.clamp(0, h - 1) as u32;
    let yb = (y0 + 1).clamp(0, h - 1) as u32;

    let p00 = eq.pixel(xa, ya);
    let p10 = eq.pixel(xb, ya);
    let p01 = eq.pixel(xa, yb);
    let p11 = eq.pixel(xb, yb);

    let mut out = [0u8; 3];
    for c in 0..3 {
        let top = p00[c] as f32 * (1.0 - fx) + p10[c] as f32 * fx;
        let bot = p01[c] as f32 * (1.0 - fx) + p11[c] as f32 * fx;
        out[c] = (top * (1.0 - fy) + bot * fy).round().clamp(0.0, 255.0) as u8;
    }
    out
}

/// Render one cube face at `face_size x face_size` by sampling the equirect,
/// its pixels spread over the face by `projection`. Rows are processed in
/// parallel, each through the SIMD [`kernel`].
#[cfg(feature = "convert")]
pub fn remap_face(eq: &RgbSlab, face: Face, projection: Projection, face_size: u32) -> RgbSlab {
    let mut out = RgbSlab::new(face_size, face_size);
    let row_stride = face_size as usize * 3;
    let planes = plane_coords(projection, face_size);

    out.data.par_chunks_mut(row_stride).enumerate().for_each(|(row, dst)| {
        let mut sx = vec![0f32; face_size as usize];
        let mut sy = vec![0f32; face_size as usize];
        face_row_coords_simd(face, &planes, row as u32, eq.w, eq.h, &mut sx, &mut sy);
        sample_row(eq, &sx, &sy, dst);
    });

    out
}

/// [`remap_face`] through the scalar oracle: the reference the kernels are
/// tested and benchmarked against.
#[cfg(feature = "convert")]
pub fn remap_face_scalar(eq: &RgbSlab, face: Face, projection: Projection, face_size: u32) -> RgbSlab {
    let mut out = RgbSlab::new(face_size, face_size);
    let row_stride = face_size as usize * 3;
    let planes = plane_coords(projection, face_size);

    out.data.par_chunks_mut(row_stride).enumerate().for_each(|(row, dst)| {
        let mut sx = vec![0f32; face_size as usize];
        let mut sy = vec![0f32; face_size as usize];
        face_row_coords(face, &planes, row as u32, eq.w, eq.h, &mut sx, &mut sy);
        for col in 0..face_size as usize {
            let rgb = sample_bilinear(eq, sx[col], sy[col]);
            dst[col * 3] = rgb[0];
            dst[col * 3 + 1] = rgb[1];
            dst[col * 3 + 2] = rgb[2];
        }
    });

    out
}
