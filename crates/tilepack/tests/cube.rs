//! The cubemap direction table must be edge-consistent (adjacent faces agree
//! along shared edges) and self-inverse. This is the production DZP
//! convention; the end-to-end orientation check against a real render is a
//! separate tiler-crate fixture (Phase 0).

use tilepack::Projection;
use tilepack::cube::{col_to_a, dir_to_face_ab, dir_to_face_texture, face_dir, row_to_b};
use tilepack::layout::Face;

fn normalize(d: [f64; 3]) -> [f64; 3] {
    let n = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
    [d[0] / n, d[1] / n, d[2] / n]
}

fn close(a: [f64; 3], b: [f64; 3]) -> bool {
    (0..3).all(|i| (a[i] - b[i]).abs() < 1e-9)
}

#[test]
fn dir_and_inverse_round_trip() {
    // Every face, a grid of (a, b), maps to a direction and back to the same
    // face and coordinates.
    for face in Face::ALL {
        for ai in 0..9 {
            for bi in 0..9 {
                let a = -0.9 + 0.225 * ai as f64;
                let b = -0.9 + 0.225 * bi as f64;
                let dir = face_dir(face, a, b);
                let (f2, a2, b2) = dir_to_face_ab(dir);
                assert_eq!(f2, face, "face for a={a} b={b} on {face:?}");
                assert!((a2 - a).abs() < 1e-9, "a mismatch on {face:?}: {a} vs {a2}");
                assert!((b2 - b).abs() < 1e-9, "b mismatch on {face:?}: {b} vs {b2}");
            }
        }
    }
}

#[test]
fn front_right_edge_meets_right_left_edge() {
    // Front's rightmost column (a = +1) and Right's leftmost column (a = -1)
    // are the same physical edge; their directions must coincide.
    for bi in 0..5 {
        let b = -0.8 + 0.4 * bi as f64;
        let front = normalize(face_dir(Face::Front, 1.0, b));
        let right = normalize(face_dir(Face::Right, -1.0, b));
        assert!(close(front, right), "front/right edge mismatch at b={b}: {front:?} vs {right:?}");
    }
}

#[test]
fn front_left_edge_meets_left_right_edge() {
    for bi in 0..5 {
        let b = -0.8 + 0.4 * bi as f64;
        let front = normalize(face_dir(Face::Front, -1.0, b));
        let left = normalize(face_dir(Face::Left, 1.0, b));
        assert!(close(front, left), "front/left edge mismatch at b={b}: {front:?} vs {left:?}");
    }
}

#[test]
fn pixel_to_face_coords_are_texel_centered() {
    // Center pixel of an even-sized face lands near (0,0) but offset by half a
    // texel; corners approach ±1.
    let g = Projection::Gnomonic;
    assert!((col_to_a(g, 0, 4) - (-0.75)).abs() < 1e-12);
    assert!((col_to_a(g, 3, 4) - 0.75).abs() < 1e-12);
    assert!((row_to_b(g, 0, 4) - (-0.75)).abs() < 1e-12);
}

#[test]
fn projections_meet_at_the_face_edges() {
    // Both projections put the face edges at plane coordinate ±1, so every
    // edge test above holds for either, and neighbouring faces meet.
    for p in [Projection::Gnomonic, Projection::EquiAngular] {
        assert!((p.plane(1.0) - 1.0).abs() < 1e-15, "{p:?}");
        assert!((p.plane(-1.0) + 1.0).abs() < 1e-15, "{p:?}");
        assert_eq!(p.plane(0.0), 0.0, "{p:?}");
    }
}

#[test]
fn texture_inverts_plane() {
    for p in [Projection::Gnomonic, Projection::EquiAngular, Projection::Unknown(9)] {
        for i in 0..=40 {
            let t = -1.0 + 0.05 * i as f64;
            assert!((p.texture(p.plane(t)) - t).abs() < 1e-12, "{p:?} t={t}");
        }
    }
}

#[test]
fn equi_angular_pixels_cover_equal_angles() {
    // Along a face's centre line every pixel spans the same angle, (π/2) / n,
    // which at n = equirect_width / 4 is exactly one equirect pixel. A
    // gnomonic face's centre pixel spans twice the angle of its edge pixel.
    let n = 2048u32;
    let edges = |p: Projection| -> Vec<f64> { (0..=n).map(|i| p.plane(2.0 * i as f64 / n as f64 - 1.0).atan()).collect() };
    let want = std::f64::consts::FRAC_PI_2 / n as f64;
    for w in edges(Projection::EquiAngular).windows(2) {
        assert!(((w[1] - w[0]) / want - 1.0).abs() < 1e-9);
    }
    let g = edges(Projection::Gnomonic);
    let (centre, edge) = (g[(n / 2) as usize + 1] - g[(n / 2) as usize], g[1] - g[0]);
    assert!((centre / edge - 2.0).abs() < 1e-3, "centre/edge = {}", centre / edge);
}

#[test]
fn a_direction_lands_on_the_texel_it_came_from() {
    for p in [Projection::Gnomonic, Projection::EquiAngular] {
        for face in Face::ALL {
            for (col, row) in [(0u32, 0u32), (17, 900), (511, 512), (1023, 1023)] {
                let dir = face_dir(face, col_to_a(p, col, 1024), row_to_b(p, row, 1024));
                let (f, s, t) = dir_to_face_texture(p, dir);
                assert_eq!(f, face);
                assert!(
                    ((s + 1.0) / 2.0 * 1024.0 - 0.5 - col as f64).abs() < 1e-9,
                    "{p:?} {face:?} col {col}"
                );
                assert!(
                    ((t + 1.0) / 2.0 * 1024.0 - 0.5 - row as f64).abs() < 1e-9,
                    "{p:?} {face:?} row {row}"
                );
            }
        }
    }
}
