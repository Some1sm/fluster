// come on it's just OpenGL
#![allow(clippy::missing_safety_doc)]

use glam::{UVec2, Vec2};
use glow::HasContext;

use crate::{TextureHandle, is_opengl_debug_enabled};

pub fn slice_as_bytes<T>(slice: &[T]) -> &[u8] {
	unsafe { std::slice::from_raw_parts(slice.as_ptr() as *const u8, size_of_val(slice)) }
}

// --- debugging ---

pub unsafe fn push_debug_group(gl: &glow::Context, message: &str) {
	if is_opengl_debug_enabled() {
		unsafe {
			gl.push_debug_group(glow::DEBUG_SOURCE_APPLICATION, 0, message);
		}
	}
}

pub unsafe fn pop_debug_group(gl: &glow::Context) {
	if is_opengl_debug_enabled() {
		unsafe {
			gl.pop_debug_group();
		}
	}
}

// --- shader compilation ---

pub unsafe fn create_shader_program(gl: &glow::Context, vert_source: &str, frag_source: &str) -> glow::Program {
	unsafe {
		let vert_shader = gl.create_shader(glow::VERTEX_SHADER).unwrap();
		{
			gl.shader_source(vert_shader, vert_source);
			gl.compile_shader(vert_shader);
		}
		verify_shader(gl, vert_shader, "vert");

		let frag_shader = gl.create_shader(glow::FRAGMENT_SHADER).unwrap();
		{
			gl.shader_source(frag_shader, frag_source);
			gl.compile_shader(frag_shader);
		}
		verify_shader(gl, frag_shader, "frag");

		let program = gl.create_program().unwrap();
		{
			gl.attach_shader(program, vert_shader);
			gl.attach_shader(program, frag_shader);

			gl.link_program(program);
			gl.use_program(Some(program));

			gl.delete_shader(vert_shader);
			gl.delete_shader(frag_shader);
		}
		verify_program(gl, program);

		program
	}
}

pub unsafe fn verify_shader(gl: &glow::Context, shader: glow::Shader, ty: &str) {
	unsafe {
		if !gl.get_shader_compile_status(shader) {
			let log = gl.get_shader_info_log(shader);

			if !log.is_empty() {
				#[cfg(feature = "logging")]
				tracing::error!("SHADER COMPILE ERROR ({ty}): {log}");
			}
		}
	}
}

pub unsafe fn verify_program(gl: &glow::Context, program: glow::Program) {
	unsafe {
		if !gl.get_program_link_status(program) {
			let log = gl.get_program_info_log(program);

			if !log.is_empty() {
				#[cfg(feature = "logging")]
				tracing::error!("PROGRAM LINK ERROR: {log}");
			}
		}
	}
}

// --- framebuffers and textures ---

#[repr(C)]
#[derive(Debug, Clone)]
pub struct Framebuffer {
	fbo: glow::Framebuffer,
	texture: TextureHandle,
	size: UVec2,
	wrapping: TextureWrapping,
}

impl Framebuffer {
	pub fn new(gl: &glow::Context, name: &str, size: UVec2, wrapping: TextureWrapping) -> Framebuffer {
		unsafe {
			let texture = gl.create_texture().unwrap();
			upload_texture(
				gl,
				texture,
				size.x,
				size.y,
				None,
				wrapping,
				TextureInterpolation::Nearest,
			);

			let fbo = gl.create_framebuffer().unwrap();
			gl.bind_framebuffer(glow::FRAMEBUFFER, Some(fbo));
			gl.framebuffer_texture_2d(
				glow::FRAMEBUFFER,
				glow::COLOR_ATTACHMENT0,
				glow::TEXTURE_2D,
				Some(texture),
				0,
			);

			if gl.check_framebuffer_status(glow::FRAMEBUFFER) != glow::FRAMEBUFFER_COMPLETE {
				#[cfg(feature = "logging")]
				tracing::error!("{name} framebuffer ({}x{}) not complete", size.x, size.y);
			}

			gl.bind_framebuffer(glow::FRAMEBUFFER, None);

			Framebuffer {
				fbo,
				texture: TextureHandle(texture),
				size,
				wrapping,
			}
		}
	}

	pub fn resize(&mut self, gl: &glow::Context, size: UVec2) {
		unsafe {
			upload_texture(
				gl,
				self.texture.0,
				size.x,
				size.y,
				None,
				self.wrapping,
				// The same as when it's new. It's drawn exactly on the pixels, so there's nothing to smooth.
				TextureInterpolation::Nearest,
			)
		};
		self.size = size;
	}

	pub fn fbo(&self) -> glow::Framebuffer {
		self.fbo
	}

	pub fn texture(&self) -> TextureHandle {
		self.texture
	}

	pub fn size(&self) -> UVec2 {
		self.size
	}
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[allow(unused)]
pub enum TextureWrapping {
	/// The integer part of the coordinate will be ignored and a repeating pattern is formed.
	Repeat,
	/// The texture will also be repeated, but it will be mirrored when the integer part of the coordinate is odd.
	MirroredRepeat,
	/// The coordinate will simply be clamped between 0 and 1.
	ClampToEdge,
	/// The coordinates that fall outside the range will be given a specified border color.
	ClampToBorder,
}

impl TextureWrapping {
	pub fn to_glenum(self) -> u32 {
		match self {
			TextureWrapping::Repeat => glow::REPEAT,
			TextureWrapping::MirroredRepeat => glow::MIRRORED_REPEAT,
			TextureWrapping::ClampToEdge => glow::CLAMP_TO_EDGE,
			TextureWrapping::ClampToBorder => glow::CLAMP_TO_BORDER,
		}
	}
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum TextureInterpolation {
	Nearest,
	Linear,
}

impl TextureInterpolation {
	fn to_glenum(self) -> u32 {
		match self {
			TextureInterpolation::Nearest => glow::NEAREST,
			TextureInterpolation::Linear => glow::LINEAR,
		}
	}
	fn to_glenum_mipmap(self) -> u32 {
		match self {
			TextureInterpolation::Nearest => glow::NEAREST,
			TextureInterpolation::Linear => glow::LINEAR_MIPMAP_LINEAR,
		}
	}
}

pub unsafe fn upload_texture(
	gl: &glow::Context,
	texture: glow::Texture,
	width: u32,
	height: u32,
	pixels: Option<&[u8]>,
	wrapping: TextureWrapping,
	interpolation: TextureInterpolation,
) {
	let clamp = wrapping.to_glenum();

	unsafe {
		gl.bind_texture(glow::TEXTURE_2D, Some(texture));

		gl.tex_image_2d(
			glow::TEXTURE_2D,
			0,
			glow::RGBA8 as i32,
			width as i32,
			height as i32,
			0,
			glow::RGBA,
			glow::UNSIGNED_BYTE,
			glow::PixelUnpackData::Slice(pixels),
		);

		gl.tex_parameter_i32(
			glow::TEXTURE_2D,
			glow::TEXTURE_MIN_FILTER,
			interpolation.to_glenum_mipmap() as i32,
		);
		gl.tex_parameter_i32(
			glow::TEXTURE_2D,
			glow::TEXTURE_MAG_FILTER,
			interpolation.to_glenum() as i32,
		);
		gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_WRAP_S, clamp as i32);
		gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_WRAP_T, clamp as i32);

		if interpolation == TextureInterpolation::Linear {
			gl.generate_mipmap(glow::TEXTURE_2D);
		}

		if pixels.is_none() {
			// clear texture (some drivers just don't do it)
			let fbo = gl.create_framebuffer().unwrap();
			gl.bind_framebuffer(glow::DRAW_FRAMEBUFFER, Some(fbo));
			gl.framebuffer_texture(glow::DRAW_FRAMEBUFFER, glow::COLOR_ATTACHMENT0, Some(texture), 0);
			gl.draw_buffer(glow::COLOR_ATTACHMENT0);
			gl.clear_buffer_f32_slice(glow::COLOR, 0, &[0.0, 0.0, 0.0, 0.0]);
			gl.delete_framebuffer(fbo);
		}
	}
}

pub unsafe fn upload_subtexture(
	gl: &glow::Context,
	texture: glow::Texture,
	x: u32,
	y: u32,
	width: u32,
	height: u32,
	pixels: Option<&[u8]>,
) {
	unsafe {
		gl.bind_texture(glow::TEXTURE_2D, Some(texture));

		if pixels.is_some() {
			gl.tex_sub_image_2d(
				glow::TEXTURE_2D,
				0,
				x as i32,
				y as i32,
				width as i32,
				height as i32,
				glow::RGBA,
				glow::UNSIGNED_BYTE,
				glow::PixelUnpackData::Slice(pixels),
			);
		} else {
			// clear subtexture (some drivers just don't do it)
			let fbo = gl.create_framebuffer().unwrap();
			gl.bind_framebuffer(glow::DRAW_FRAMEBUFFER, Some(fbo));
			gl.framebuffer_texture(glow::DRAW_FRAMEBUFFER, glow::COLOR_ATTACHMENT0, Some(texture), 0);
			gl.enable(glow::SCISSOR_TEST);
			gl.scissor(x as i32, y as i32, width as i32, height as i32);
			gl.draw_buffer(glow::COLOR_ATTACHMENT0);
			gl.clear_buffer_f32_slice(glow::COLOR, 0, &[0.0, 0.0, 0.0, 0.0]);
			gl.delete_framebuffer(fbo);
			gl.disable(glow::SCISSOR_TEST);
		}
	}
}

// What was a whole pixel isn't exactly one anymore after dividing by the scale factor and multiplying again.
const PIXEL_TOLERANCE: f32 = 0.01;

/// The closest whole pixel of the screen, in units of the layout.
pub fn round_to_pixels(v: Vec2, scale_factor: f32) -> Vec2 {
	(v * scale_factor).round() / scale_factor
}

/// The whole pixel of the screen to the top left, in units of the layout.
pub fn floor_to_pixels(v: Vec2, scale_factor: f32) -> Vec2 {
	(v * scale_factor + PIXEL_TOLERANCE).floor() / scale_factor
}

/// The whole pixel of the screen to the bottom right, in units of the layout.
pub fn ceil_to_pixels(v: Vec2, scale_factor: f32) -> Vec2 {
	(v * scale_factor - PIXEL_TOLERANCE).ceil() / scale_factor
}

#[cfg(test)]
mod tests {
	use super::*;
	use glam::vec2;

	#[test]
	fn whole_pixels_stay() {
		for scale in [1.0, 1.1, 1.25, 1.5, 1.75, 2.0, 2.4] {
			for pixel in 0..4000 {
				let pixel = Vec2::splat(pixel as f32);
				let v = pixel / scale;
				for snapped in [
					round_to_pixels(v, scale),
					floor_to_pixels(v, scale),
					ceil_to_pixels(v, scale),
				] {
					assert_eq!((snapped * scale).round(), pixel, "{scale}");
				}
			}
		}
	}

	#[test]
	fn everything_else_moves_to_one() {
		assert_eq!(round_to_pixels(vec2(3.0, 5.0), 1.25) * 1.25, vec2(4.0, 6.0));
		assert_eq!(floor_to_pixels(vec2(3.0, 5.0), 1.25) * 1.25, vec2(3.0, 6.0));
		assert_eq!(ceil_to_pixels(vec2(3.0, 5.0), 1.25) * 1.25, vec2(4.0, 7.0));
	}
}
