//! Headless CPU rendering of PRC 3D models (ISO 14739-1) to an RGBA image.
//!
//! Layer L3: depends only on `craft-prc`. [`assemble`] turns a parsed [`craft_prc::PrcFile`]
//! into world-space meshes; [`render`] draws them from a [`Camera`] with one depth-tested sample per
//! pixel centre and a light at the camera; [`nav`] turns a viewer's input into that camera.
//! GUI-free; spread over the CPU's cores on desktop, one thread on wasm32.
//! The image size is capped by [`MAX_RENDER_PIXELS`], the drawing work by [`MAX_RENDER_WORK`] and the
//! assembled model by [`MAX_ASSEMBLED_TRIANGLES`] and [`MAX_ASSEMBLED_VERTICES`]; bad input is an
//! error, never a panic.
#![forbid(unsafe_code)]
#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::unimplemented, clippy::todo, clippy::unreachable)]

mod assemble;
pub mod edges;
pub mod export;
pub mod measure;
pub mod nav;
mod outline;
mod raster;
mod render;
pub mod shapes;
mod vec3;

pub use assemble::{MAX_ASSEMBLED_TRIANGLES, MAX_ASSEMBLED_VERTICES, WorldMesh, assemble, place};
pub use outline::outline_edges;
pub use render::{
    Bounds, Camera, Frame, HIGHLIGHT, Image, Lighting, Look, MAX_RENDER_PIXELS, MAX_RENDER_WORK, OUTLINE, Place, Projection, RenderError, RenderOptions,
    Section, ViewLens, ViewSide, render, render_look,
};
