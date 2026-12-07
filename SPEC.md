# tilepack container format

Version 1, draft. Magic `TPCK`, file extension `.tpc`.

## Overview

A tilepack is a single-file, header-first container for tiled image
pyramids, designed to be read over HTTP range requests from immutable
object storage. One file holds one photographic asset as one or more
**band groups** — RGB imagery, near-infrared, thermal, depth — sharing
one geometry (a planar raster or a cubemap), each group a pyramid of
independently fetchable tiles.

Design goals:

- **Open in one request.** Header, group descriptors, and the complete
  tile index sit at the front of the file, so a single small range
  request yields everything needed to plan all further reads.
- **One request per tile.** The index stores absolute byte offsets;
  no per-tile probing, no directory walking.
- **Band-selective streaming.** Each group's blobs are contiguous,
  each level run inside a group is contiguous. Fetching one band at
  one level is a single coalescible range.
- **Raw values, not just display pixels.** Raw-value bands carry
  sample type, radiometric mapping, and a nodata sentinel, so clients
  can window and colormap on the GPU.
- **Cheap composition.** Adding a band group to an existing file is a
  blob-run concatenation plus a header/index rewrite. Tiles are never
  re-encoded and never reordered.

Non-goals: general archive features, in-place mutation, container-level
compression (tiles are individually compressed), and asset metadata.
Pose, orientation, capture time, and provenance deliberately do **not**
live in the container — they belong to whatever catalog or API serves
the file. Likewise the container does not distinguish a perspective
photo from an equirectangular panorama; a planar tilepack is just a
raster, and projection semantics are asset-level knowledge.

All integers are little-endian. All reserved bytes MUST be written as
zero and ignored by readers.

## Layout

```text
┌────────────────────────────────────┐
│ header             24 bytes        │
│ group descriptors  48 × group_count│
│ tile index         8 × (tiles + 1) │
│ tile blobs         …               │
└────────────────────────────────────┘
```

The tile count is fully computable from the header and descriptors, so
after reading the first 24 bytes a reader knows the exact byte length
of the descriptor table and index.

## Header

| offset | size | field |
|--------|------|-------|
| 0      | 4    | magic `TPCK` |
| 4      | 1    | version, 1 |
| 5      | 1    | face_count — 1 planar, 6 cubemap |
| 6      | 1    | levels — pyramid level count, level 0 is coarsest |
| 7      | 1    | group_count, at least 1 |
| 8      | 2    | tile_size in pixels, e.g. 512 (u16) |
| 10     | 1    | projection — how cube face pixels are spread: 0 gnomonic, 1 equi-angular |
| 11     | 1    | reserved |
| 12     | 4    | root_w — finest-level width in pixels (u32) |
| 16     | 4    | root_h — finest-level height in pixels (u32) |
| 20     | 4    | reserved |

Cubemap files (`face_count = 6`) require `root_w == root_h`; the root
dimensions describe each face. `projection` is defined under
[Cubemap convention](#cubemap-convention); planar files MUST write 0.
Byte 10 was reserved before the field existed, so every earlier file
reads as gnomonic.

## Group descriptor

48 bytes per group, `group_count` entries immediately after the header.

| offset | size | field |
|--------|------|-------|
| 0      | 1    | semantic — 0 rgb, 1 nir, 2 tir, 3 depth, 240–255 private use |
| 1      | 1    | codec — 0 jpeg, 1 webp, 2 webp-split16, 3 depthpack, 4 jpegxl |
| 2      | 1    | sample — 0 rgb8, 1 gray8, 2 u16 |
| 3      | 1    | flags — bit 0 untiled, bit 1 nearest downsample |
| 4      | 1    | level_count — number of file levels covered, at least 1 |
| 5      | 1    | level_skip — finest file levels this group omits, usually 0 |
| 6      | 2    | reserved |
| 8      | 8    | scale (f64) |
| 16     | 8    | offset (f64) |
| 24     | 2    | nodata sentinel in counts (u16) |
| 26     | 2    | min — default display window low, in counts (u16) |
| 28     | 2    | max — default display window high, in counts (u16) |
| 30     | 2    | reserved |
| 32     | 8    | unit — ASCII, null-padded, opaque |
| 40     | 8    | reserved |

Radiometry (`scale`, `offset`, `nodata`, `min`, `max`, `unit`) applies
to raw-value groups (`sample` gray8 or u16): physical value =
count × scale + offset, and `unit` labels the result (`"m"`, `"K"`, …)
without ever being interpreted by the container. Display imagery
groups (rgb8) write all radiometry fields as zero.

Counts are u16, so `scale` trades range against precision: a 1 mm
lattice reaches 65.5 m, 1 cm reaches 655 m, 0.01 K reaches 655 K.
Writers pick the coarsest scale whose quantization error sits below
the sensor's own error floor.

For `depthpack` groups the radiometry fields MUST equal the
corresponding fields in every blob's own header; the duplication lets a
client configure units and display windows before fetching any tile.

A group covers a contiguous window of `level_count` file levels ending
`level_skip` levels below the finest: file levels
`levels − level_skip − level_count` through `levels − 1 − level_skip`.
Writers MUST satisfy `level_skip + level_count <= levels`.
`level_skip = 0` — the common case — anchors the group at the finest
level, so `level_count = n, level_skip = 0` means the finest *n*
levels.

A non-zero `level_skip` stores a band whose native resolution is
coarser than the primary imagery at the file level whose dimensions
match it, rather than upsampling it to a fake full-resolution level: a
900 px depth field beside 3600 px RGB cube faces is a group with
`level_skip = 2, level_count = 1`. Bands MUST be stored at the exact
level dimensions `w(L) × h(L)`; writers producing a derived band (a
depth field resampled into the cube) MUST pick the file level nearest
the band's native resolution and resample to it. Leaving a group's
finest levels absent is NOT a substitute for `level_skip` — absent
tiles are nodata content, not a fetch-coarser signal.

**Groups in one file are co-registered at shared levels**: two groups
covering the same file level have identical pixel dimensions, an
identical tile grid (untiled groups aside), and identical normalized
face coordinates. A
client may sample one band's level-`L` texels and another band's
level-`L` texels through the same coordinates, texel-for-texel — the
property that makes multi-band files worth having.

The `untiled` flag replaces the tile grid with exactly one blob per
face per level, covering the whole face. Use it when clients always
consume the band whole (for example a panorama depth field fetched once
for reprojection). Untiled trades request count for decode
concentration — one blob for a full-resolution panorama field is a
CPU-scale decode, so single-threaded clients should hand it to a
worker or thread pool rather than decode inline.

## Pyramid geometry

Level `levels − 1` is the finest at `root_w × root_h`. Dimensions at
level `L`:

```text
w(L) = ceil(root_w / 2^(levels − 1 − L))
h(L) = ceil(root_h / 2^(levels − 1 − L))
```

When a **tiled** group covers level 0, writers MUST choose `levels`
such that `max(w(0), h(0)) <= tile_size` — the coarsest level is a
single tile per face. Untiled groups are exempt: they store one blob
per face per level regardless of size, so the single-tile property
holds trivially, and a depth-only untiled sibling may have `levels = 1`
at full resolution. The primary display group SHOULD cover the full
pyramid (`level_count = levels`) so it always has a single-tile
overview. Cubemap writers SHOULD choose
`root_w = tile_size × 2^(levels − 1)` so every level halves exactly and
every tile is square; producers that resample into the cube anyway
(equirect stitching) get this for free. When they do not, the coarsest
level may be smaller than `tile_size`; readers MUST accept a coarsest
level below `tile_size` (it follows directly from the pyramid formula).

The tile grid at level `L` is `ceil(w(L) / tile_size)` columns by
`ceil(h(L) / tile_size)` rows. Tiles have no overlap and no padding;
right and bottom edge tiles are smaller. Tile pixel dimensions are
therefore exact from the header alone — clients never need to decode a
tile to learn its size.

## Tile index

Immediately after the descriptors: an array of u64 absolute file
offsets, one per tile in canonical order, plus one final end offset.
The byte length of tile `i` is `offset[i+1] − offset[i]`; zero length
means the tile is absent.

An absent tile is content, not an error: readers render it as nodata
(raw-value groups) or leave it transparent (display groups), and
completeness gates such as "coarse shell loaded" MUST count absent
tiles as satisfied. Display imagery groups SHOULD be dense. The
canonical encoding of an absent tile is two equal adjacent offsets
(`offset[i+1] == offset[i]`); runs of absent tiles are runs of equal
offsets.

Blobs have no alignment requirement and are stored back to back —
lengths are derived by subtraction, so any padding between blobs would
be miscounted into a tile's length. Alignment buys nothing here: HTTP
ranges are byte-granular and every codec accepts a byte slice.

Canonical order:

```text
for each group, in descriptor order
  for each level the group covers, coarse to fine
    for each face: front, back, left, right, down, up
      for each row, top to bottom
        for each column, left to right
```

Offsets MUST be non-decreasing and blobs MUST be stored in canonical
order. This is what makes group and level runs contiguous, and what
makes composition cheap: appending a group appends one blob run and
rewrites only the header, descriptors, and index.

Order groups by display priority — the primary display band (usually
rgb) first, so a client's opening prefix request also captures that
band's coarsest levels.

## Cubemap convention

Directions are expressed in the panorama's local frame: right-handed,
Z up. How that frame is oriented in the world (heading, pose) is
asset-level metadata outside the container. Pixel `(col, row)` of a
face, with row 0 at the top of the image, has texture coordinates

```text
s = 2 (col + 0.5) / w − 1
t = 2 (row + 0.5) / h − 1
```

which the header's `projection` turns into plane coordinates
`a = P(s)`, `b = P(t)`, where the view ray crosses the face of the cube
of half-width 1:

| projection | P(s) | inverse |
|------------|------|---------|
| 0 gnomonic | `s` | `a` |
| 1 equi-angular | `tan(π/4 · s)` | `atan(a) / (π/4)` |

A gnomonic face spreads its pixels in equal steps on the plane, so a
pixel at the face's centre spans twice the angle of one at its edge.
An equi-angular face (the EAC of Google's VR video) spreads them in
equal steps of angle: every pixel spans `(π/2) / w`. Converting an
equirectangular panorama of width `W`, an equi-angular face of `W / 4`
keeps the source's detail everywhere; a gnomonic face needs `W / π` to
keep it at its centre, 62% more pixels, and at `W / 4` keeps 79% there.
Both map `±1` to `±1`, so faces meet at the same edges either way.

The view direction per face, in plane coordinates, is

| face  | direction (dx, dy, dz) |
|-------|------------------------|
| front | (−1, −a, −b) |
| back  | ( 1,  a, −b) |
| left  | (−a,  1, −b) |
| right | ( a, −1, −b) |
| down  | ( b, −a, −1) |
| up    | (−b, −a,  1) |

This is the convention shipped by the reference converter and the
consuming viewer; the reference implementation's remap is validated
end-to-end against it (each face's in-plane gradients and center axis
are checked so no mirror or axis swap slips through). The table is
edge-consistent: the front face's right edge (`a = 1`) equals the right
face's left edge (`a = −1`), the front face's top edge continues onto
the up face, and so on around the cube. Writers producing faces from
equirectangular sources MUST reproduce this convention exactly — a sign
error renders panoramas mirrored.

The projection is a property of the file: every group of a cubemap,
depth included, is spread over its faces the same way, which is what
keeps them co-registered. A reader that does not know a `projection`
value SHOULD draw the faces as gnomonic, which is what a reader
written before the field does: the faces still meet at their edges,
and inside a face an equi-angular pixel lands up to about 4° from
where it belongs. A reader that places pixels precisely (depth,
measurement) SHOULD refuse instead.

## Codecs

Every blob, whatever its codec, MUST decode to exactly the tile
dimensions implied by the header — clients never decode a tile to
learn its size, so a mismatch is a writer bug and readers MAY treat it
as a hard error.

**0 jpeg.** Baseline JPEG, sRGB display imagery. `sample` rgb8.

**1 webp.** WebP, lossy or lossless; display imagery (rgb8) or 8-bit
raw gray (gray8, radiometry applies).

**2 webp-split16.** Lossless WebP RGB carrying a u16 count per pixel as
`count = R × 256 + G`. Writers MUST set the B channel to zero; readers
MUST ignore it. Lossless WebP is byte-exact through
browser decode paths, and the reconstruction is linear in R and G, so
GPU bilinear filtering of the split channels interpolates counts
correctly — reconstruct first, then window and colormap. That holds
only where the whole 2×2 filter footprint is valid: a nodata sentinel
inside the footprint bleeds into the interpolated count, so groups
that use nodata need nearest sampling or nodata-aware manual
filtering near holes. Suited to continuous fields (near-infrared,
thermal).

**3 depthpack.** One [depthpack](https://github.com/360-geo/depthpack)
blob per tile, each a self-describing `DPCK` unit. Decodes to raw u16
counts or directly to physical f32 with NaN nodata. Suited to fields
with hard discontinuities that must never be interpolated across —
depth above all — where clients sample nearest or apply their own
edge-aware filtering.

**4 jpegxl.** JPEG XL display imagery (`sample` rgb8 or gray8).
Reserved ahead of broad browser adoption; readers on platforms without
a decoder skip the group per the versioning rules. JPEG XL can
losslessly re-compress existing JPEG tiles, so a repack MAY transcode
a jpeg group to jpegxl without generation loss.

## Downsampling rules for writers

- Display imagery: any good resampler (Lanczos and friends).
- Continuous raw fields (nir, tir): mean of valid counts, nodata-aware
  — nodata texels do not contribute, all-nodata footprints stay nodata.
- Discontinuous fields (depth): averaging across silhouettes invents
  values that exist nowhere. Either build no pyramid
  (`level_count = 1`, with `level_skip` anchoring the single level at
  the band's native resolution) or set the nearest-downsample flag and
  decimate.

## HTTP access pattern

Informative. The front matter of a file with `g` groups and `T` total
tiles is exactly

```text
24 + 48 g + 8 (T + 1) bytes
```

A single-group cubemap with 8192 px faces at tile size 512 has
T = 2046 and 16,448 bytes of front matter — just over 16 KB — and a
16384 px cubemap has a ~64 KB index, so clients SHOULD open with a
64 KB range request (`Range: bytes=0-65535`); total file size comes
from the `Content-Range` response header. When the front matter
extends past the opening request, one follow-up range completes it.
Tile blobs themselves rarely ride along in the opening request — a
512 px JPEG tile is tens of kilobytes — but because groups are ordered
by display priority, the primary band's coarsest tiles sit immediately
after the front matter and are the natural first data fetch.

When the index itself is too large to fetch whole (a WMTS-scale planar
level runs to millions of tiles — tens of MB of index), a client MAY
instead read only the header and descriptor table and then fetch, per
tile, the 16 bytes at

```text
24 + 48 g + 8 i        (i = the tile's canonical ordinal)
```

which hold that tile's start and end offsets. Such a client forgoes the
whole-index validation pass and MUST instead validate each entry it
reads: `start ≤ end`, `start ≥` front-matter length, and `end ≤` the
file length when known. Equal offsets mean an absent tile, as above.

Every tile is exactly one range request at a known offset. Canonical
order keeps a level's tiles contiguous per row, so clients can merge
adjacent index entries into span requests; when doing so, keep the
request granularity consistent between prefetch and demand paths —
byte-identical ranges are what HTTP caches deduplicate.

## Sibling files

Informative. Bands produced by different pipelines may ship as separate
tilepack files next to the primary asset (for example
`photo.tpc` and `photo.depth.tpc`) rather than coupling those pipelines
at write time. Siblings MAY use a different parameterization than the
primary — an equirectangular depth field next to a cubemap color file —
because co-registration is a property of the asset, not the pixel grid.
A later batch job can merge siblings into one file by concatenating
blob runs and rewriting the front matter; tiles are never re-encoded.
A lower-resolution sibling whose root equals the primary's dimensions
at some pyramid level merges by re-anchoring its groups onto that level
(adding the difference to `level_skip`); per-level geometry is
identical by the nested-ceil halving identity, so blobs still transfer
verbatim.

## Versioning

The version byte increments only on incompatible **layout** changes.
The codec, semantic, and sample registries are additive: new values are
assigned without bumping the version, because the index geometry stays
computable and readers skip groups they do not understand. A new image
codec therefore ships as a new codec value, not a new format version.
Readers MUST reject unknown versions and `face_count` values other than
1 and 6. A group with an unknown codec or semantic value is skipped, not
fatal — the index geometry is still computable from its descriptor, so
the remaining groups stay readable and new band types can be added
without breaking old readers. The projection registry is additive in
the same way: a new projection is a new value, and readers that do not
know it fall back as [Cubemap convention](#cubemap-convention)
describes. Reserved bytes and unknown flag bits MUST be ignored and are
available for backward-compatible extension.
