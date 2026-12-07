//! End-to-end orientation check against the production cube convention.
//!
//! The equirect is painted so each pixel's RGB encodes its unit direction
//! `(x, y, z)`. After remapping, each face's in-plane gradients must match the
//! convention's `(a, b)` axes: moving +a (column) or +b (row) changes exactly
//! the direction components the `face_dir` table predicts. This catches any
//! mirror or axis swap without needing a human to look at a render.

use std::f64::consts::{PI, TAU};

use tilepack::Projection;
use tilepack::cube::{col_to_a, face_dir, row_to_b};
use tilepack::layout::Face;
use tilepack_tiler::RgbSlab;
use tilepack_tiler::remap::remap_face;

fn enc(v: f64) -> u8 {
    (((v + 1.0) * 0.5 * 255.0).round()).clamp(0.0, 255.0) as u8
}

/// Paint a W x H (2:1) equirect where each pixel encodes its unit direction.
fn painted_equirect(w: u32, h: u32) -> RgbSlab {
    let mut slab = RgbSlab::new(w, h);
    for py in 0..h {
        let lat = PI * (py as f64 + 0.5) / h as f64;
        let (slat, clat) = (lat.sin(), lat.cos());
        for px in 0..w {
            let lon = TAU * (px as f64 + 0.5) / w as f64;
            let x = slat * lon.cos();
            let y = slat * lon.sin();
            let z = clat;
            slab.set_pixel(px, py, [enc(x), enc(y), enc(z)]);
        }
    }
    slab
}

/// For each face: which color channel changes along +column (+a) and +row
/// (+b), and with what sign, per the production `face_dir` table.
/// dir = face_dir(face, a, b); channels are (R,G,B) = (x,y,z).
fn expected(face: Face) -> ((usize, i32), (usize, i32)) {
    match face {
        // front (-1, -a, -b): +a -> y down (G-), +b -> z down (B-)
        Face::Front => ((1, -1), (2, -1)),
        // back (1, a, -b): +a -> y up (G+), +b -> z down (B-)
        Face::Back => ((1, 1), (2, -1)),
        // left (-a, 1, -b): +a -> x down (R-), +b -> z down (B-)
        Face::Left => ((0, -1), (2, -1)),
        // right (a, -1, -b): +a -> x up (R+), +b -> z down (B-)
        Face::Right => ((0, 1), (2, -1)),
        // down (b, -a, -1): +a -> y down (G-), +b -> x up (R+)
        Face::Down => ((1, -1), (0, 1)),
        // up (-b, -a, 1): +a -> y down (G-), +b -> x down (R-)
        Face::Up => ((1, -1), (0, -1)),
    }
}

#[test]
fn face_orientation_matches_production_convention() {
    let eq = painted_equirect(1024, 512);
    let face_size = 256u32;
    let c = face_size / 2;
    let d = face_size / 4;

    for (face, projection) in Face::ALL
        .into_iter()
        .flat_map(|f| [Projection::Gnomonic, Projection::EquiAngular].map(|p| (f, p)))
    {
        let slab = remap_face(&eq, face, projection, face_size);
        let center = slab.pixel(c, c);
        let col_shift = slab.pixel(c + d, c);
        let row_shift = slab.pixel(c, c + d);

        let ((col_ch, col_sign), (row_ch, row_sign)) = expected(face);

        let col_delta = col_shift[col_ch] as i32 - center[col_ch] as i32;
        let row_delta = row_shift[row_ch] as i32 - center[row_ch] as i32;

        assert!(
            col_delta.signum() == col_sign,
            "{face:?} {projection:?}: +column should change channel {col_ch} with sign {col_sign}, got delta {col_delta}",
        );
        assert!(
            row_delta.signum() == row_sign,
            "{face:?} {projection:?}: +row should change channel {row_ch} with sign {row_sign}, got delta {row_delta}",
        );
    }
}

#[test]
fn face_centers_point_at_expected_axes() {
    let eq = painted_equirect(1024, 512);
    let face_size = 256u32;
    let c = face_size / 2;

    // Center of each face points along its constant axis; the encoding of that
    // axis component should be near 0 or 255, the others near 128.
    let checks = [
        (Face::Front, 0usize, 0u8), // -x -> R ~ 0
        (Face::Back, 0, 255),       // +x -> R ~ 255
        (Face::Left, 1, 255),       // +y -> G ~ 255
        (Face::Right, 1, 0),        // -y -> G ~ 0
        (Face::Down, 2, 0),         // -z -> B ~ 0
        (Face::Up, 2, 255),         // +z -> B ~ 255
    ];
    for (face, ch, want) in checks {
        for projection in [Projection::Gnomonic, Projection::EquiAngular] {
            let slab = remap_face(&eq, face, projection, face_size);
            let px = slab.pixel(c, c);
            let diff = (px[ch] as i32 - want as i32).abs();
            assert!(diff < 12, "{face:?} {projection:?}: channel {ch} center = {} want ~{want}", px[ch]);
        }
    }
}

/// The color a direction is painted with, as the equirect encodes it.
fn painted(dir: [f64; 3]) -> [u8; 3] {
    let n = (dir[0] * dir[0] + dir[1] * dir[1] + dir[2] * dir[2]).sqrt();
    [enc(dir[0] / n), enc(dir[1] / n), enc(dir[2] / n)]
}

fn worst_diff(a: [u8; 3], b: [u8; 3]) -> i32 {
    (0..3).map(|i| (a[i] as i32 - b[i] as i32).abs()).max().unwrap()
}

#[test]
fn every_projection_puts_each_pixel_where_its_projection_says() {
    // Each face pixel must hold the direction `face_dir` gives for its own
    // projection's plane coordinates. Halfway between centre and edge the two
    // projections disagree by about 4°, nine color levels, so the check also
    // proves the converter did not quietly write the other one.
    let eq = painted_equirect(4096, 2048);
    let n = 256u32;
    let probes = [
        (n / 4, n / 4),
        (3 * n / 4, n / 4),
        (n / 4, 3 * n / 4),
        (3 * n / 4, 3 * n / 4),
        (n / 2, n / 4),
    ];
    for projection in [Projection::Gnomonic, Projection::EquiAngular] {
        let other = match projection {
            Projection::Gnomonic => Projection::EquiAngular,
            _ => Projection::Gnomonic,
        };
        for face in Face::ALL {
            let slab = remap_face(&eq, face, projection, n);
            for (col, row) in probes {
                let got = slab.pixel(col, row);
                let own = painted(face_dir(face, col_to_a(projection, col, n), row_to_b(projection, row, n)));
                let wrong = painted(face_dir(face, col_to_a(other, col, n), row_to_b(other, row, n)));
                assert!(
                    worst_diff(got, own) <= 2,
                    "{projection:?} {face:?} ({col},{row}): {got:?} want {own:?}"
                );
                assert!(
                    worst_diff(got, wrong) >= 5,
                    "{projection:?} {face:?} ({col},{row}): {got:?} also fits {other:?}"
                );
            }
        }
    }
}
