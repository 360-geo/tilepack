//! Cubemap face geometry.
//!
//! This encodes the **production convention** used by the legacy DZP
//! converter and the production viewer, so tiles produced here render
//! identically to today's panoramas. The direction functions match the legacy
//! per-face orientation exactly:
//!
//! ```text
//! front (−1, −a, −b)   back  ( 1,  a, −b)
//! left  (−a,  1, −b)   right ( a, −1, −b)
//! down  ( b, −a, −1)   up    (−b, −a,  1)
//! ```
//!
//! `(a, b)` are **plane coordinates**: where the view ray crosses the face of
//! the cube of half-width 1, each in `[-1, 1]`. How a face's pixels are spread
//! over that plane is the file's [`Projection`]: a pixel's **texture
//! coordinate** `t = 2 (i + 0.5) / n − 1` (column or row `i` of `n`) becomes
//! the plane coordinate [`Projection::plane`]. Only that step depends on the
//! projection; the direction table above does not.
//!
//! Because this module is the one source of truth, a convention change is a
//! change here, checked end to end by the tiler's orientation test.

use std::f64::consts::FRAC_PI_4;

use crate::layout::Face;

/// How a cubemap face's pixels are spread over the face (header byte 10).
///
/// A gnomonic face puts its pixels in equal steps on the plane, so they cover
/// half the angle at the face's centre that they cover at its edges: a face
/// of `equirect_width / 4` holds 79% of the equirect's detail where you look
/// straight at it, and needs `equirect_width / π` to hold all of it. An
/// equi-angular face (Google's EAC) puts them in equal steps of angle, so
/// `equirect_width / 4` keeps every pixel of the equirect, everywhere, in the
/// same pixel count.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Projection {
    /// Equal steps on the face plane: plane coordinate = texture coordinate.
    /// Every tilepack written before the field existed, every planar file.
    #[default]
    Gnomonic,
    /// Equal steps of angle: plane coordinate = `tan(π/4 · t)`.
    EquiAngular,
    /// A value this version does not know. Parsing keeps it, so the file
    /// still opens and repack and composition carry it through unchanged.
    /// Its pixels map as [`Projection::Gnomonic`]'s do, which is what a reader
    /// that predates the field shows; check [`Projection::is_known`] to
    /// refuse instead.
    Unknown(u8),
}

impl Projection {
    /// The projection a header byte names.
    pub const fn from_u8(value: u8) -> Projection {
        match value {
            0 => Projection::Gnomonic,
            1 => Projection::EquiAngular,
            other => Projection::Unknown(other),
        }
    }

    /// The header byte.
    pub const fn as_u8(self) -> u8 {
        match self {
            Projection::Gnomonic => 0,
            Projection::EquiAngular => 1,
            Projection::Unknown(value) => value,
        }
    }

    /// Whether this version knows how the projection spreads pixels.
    pub const fn is_known(self) -> bool {
        !matches!(self, Projection::Unknown(_))
    }

    /// Plane coordinate (`a` or `b` of [`face_dir`]) for a texture coordinate
    /// `t` in `[-1, 1]` across the face. Exact at the edges: `±1` maps to `±1`
    /// in every projection, so neighbouring faces meet as before.
    pub fn plane(self, t: f64) -> f64 {
        match self {
            Projection::EquiAngular => (FRAC_PI_4 * t).tan(),
            Projection::Gnomonic | Projection::Unknown(_) => t,
        }
    }

    /// Texture coordinate for a plane coordinate: the inverse of
    /// [`Projection::plane`]. Pixel column `(t + 1) / 2 · n − 0.5` of `n`.
    pub fn texture(self, plane: f64) -> f64 {
        match self {
            Projection::EquiAngular => plane.atan() / FRAC_PI_4,
            Projection::Gnomonic | Projection::Unknown(_) => plane,
        }
    }
}

/// Texture coordinate of pixel `i` of `n`, texel-center convention: `−1` and
/// `1` are the face's outer edges.
pub fn texel_to_texture(i: u32, n: u32) -> f64 {
    2.0 * (i as f64 + 0.5) / n as f64 - 1.0
}

/// Face coordinate `a` (horizontal) for a pixel column.
pub fn col_to_a(projection: Projection, col: u32, width: u32) -> f64 {
    projection.plane(texel_to_texture(col, width))
}

/// Face coordinate `b` (vertical) for a pixel row, row 0 at the top.
pub fn row_to_b(projection: Projection, row: u32, height: u32) -> f64 {
    projection.plane(texel_to_texture(row, height))
}

/// View direction in the panorama's local frame (Z up, right-handed) for a
/// face and its plane coordinates `(a, b)`. The returned vector is not
/// normalized; its length is `sqrt(1 + a^2 + b^2)`.
pub fn face_dir(face: Face, a: f64, b: f64) -> [f64; 3] {
    match face {
        Face::Front => [-1.0, -a, -b],
        Face::Back => [1.0, a, -b],
        Face::Left => [-a, 1.0, -b],
        Face::Right => [a, -1.0, -b],
        Face::Down => [b, -a, -1.0],
        Face::Up => [-b, -a, 1.0],
    }
}

/// The face and plane coordinates `(a, b)` a direction lands on. Inverse of
/// [`face_dir`] up to the ray's scale. A texture position needs
/// [`Projection::texture`] on top; [`dir_to_face_texture`] does both.
pub fn dir_to_face_ab(dir: [f64; 3]) -> (Face, f64, f64) {
    let [x, y, z] = dir;
    let (ax, ay, az) = (x.abs(), y.abs(), z.abs());
    if ax >= ay && ax >= az {
        if x < 0.0 {
            let s = -1.0 / x; // Front: [-1, -a, -b]
            (Face::Front, -(y * s), -(z * s))
        } else {
            let s = 1.0 / x; // Back: [1, a, -b]
            (Face::Back, y * s, -(z * s))
        }
    } else if ay >= az {
        if y > 0.0 {
            let s = 1.0 / y; // Left: [-a, 1, -b]
            (Face::Left, -(x * s), -(z * s))
        } else {
            let s = -1.0 / y; // Right: [a, -1, -b]
            (Face::Right, x * s, -(z * s))
        }
    } else if z < 0.0 {
        let s = -1.0 / z; // Down: [b, -a, -1]
        (Face::Down, -(y * s), x * s)
    } else {
        let s = 1.0 / z; // Up: [-b, -a, 1]
        (Face::Up, -(y * s), -(x * s))
    }
}

/// The face and texture coordinates `(s, t)`, each in `[-1, 1]`, a direction
/// lands on: [`dir_to_face_ab`] then [`Projection::texture`] on each axis.
pub fn dir_to_face_texture(projection: Projection, dir: [f64; 3]) -> (Face, f64, f64) {
    let (face, a, b) = dir_to_face_ab(dir);
    (face, projection.texture(a), projection.texture(b))
}
