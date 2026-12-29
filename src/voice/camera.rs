/*
 * Copyright (C) 2026 Some1sm
 *
 * This file is part of Fluster.
 *
 * Fluster is free software: you can redistribute it and/or modify it under the
 * terms of the GNU Affero General Public License as published by the Free
 * Software Foundation, either version 3 of the License, or (at your option) any
 * later version.
 *
 * Fluster is distributed in the hope that it will be useful, but WITHOUT ANY
 * WARRANTY; without even the implied warranty of MERCHANTABILITY or FITNESS FOR
 * A PARTICULAR PURPOSE. See the GNU Affero General Public License for more
 * details.
 *
 * You should have received a copy of the GNU Affero General Public License
 * along with Fluster. If not, see <https://www.gnu.org/licenses/>.
 */
//! Pictures of the camera.
//!
//! It's the one from the settings, or the first one that works. The environment variable `FLUSTER_CAMERA` can name
//! the file of another one, or `test` for a picture that is made up.

use std::time::Instant;

use livekit::webrtc::video_frame::I420Buffer;

use super::capture::{FRAMES_PER_SECOND, Sink, wait_for_next};

const TEST: &str = "test";

/// The names of all cameras.
pub fn list() -> Vec<String> {
	match std::env::var("FLUSTER_CAMERA") {
		Ok(name) if name == TEST => vec!["Stripes".into(), "Other stripes".into()],
		Ok(name) => vec![name],
		Err(_) => device::list().into_iter().map(|(name, _)| name).collect(),
	}
}

pub fn capture(sink: &mut Sink, name: Option<&str>) -> Result<(), String> {
	match std::env::var("FLUSTER_CAMERA") {
		Ok(camera) if camera == TEST => {
			capture_test_picture(sink, name == Some("Other stripes"));
			Ok(())
		}
		Ok(path) => device::capture(sink, &[path.into()]),
		Err(_) => {
			let mut cameras = device::list();
			// The one that was chosen comes first. If it isn't there, any other one is better than none.
			cameras.sort_by_key(|(found, _)| Some(found.as_str()) != name);
			let paths: Vec<_> = cameras.into_iter().map(|(_, path)| path).collect();
			device::capture(sink, &paths)
		}
	}
}

/// Colorful stripes that move.
fn capture_test_picture(sink: &mut Sink, is_other: bool) {
	let mut last = Instant::now();
	let mut offset = 0;
	while !sink.is_stopped() {
		let mut buffer = I420Buffer::new(1280, 720);
		let (stride_y, stride_u, stride_v) = buffer.strides();
		let (y, u, v) = buffer.data_mut();
		for (plane, stride, shift) in [(y, stride_y, 0), (u, stride_u, 1), (v, stride_v, 1)] {
			for (row, line) in plane.chunks_mut(stride as usize).enumerate() {
				for (column, value) in line.iter_mut().enumerate() {
					let (column, row) = (column << shift, row << shift);
					*value = match shift {
						0 if is_other => 60 + ((row + offset) / 8 % 128) as u8,
						0 => 60 + ((column + offset) / 8 % 128) as u8,
						_ if stride_u == stride => (column / 5) as u8,
						_ => (row / 3) as u8,
					};
				}
			}
		}
		sink.put(buffer);
		offset += 4;
		wait_for_next(&mut last, FRAMES_PER_SECOND);
	}
}

#[cfg(not(target_os = "linux"))]
mod device {
	use std::path::PathBuf;

	use super::Sink;

	pub fn list() -> Vec<(String, PathBuf)> {
		Vec::new()
	}

	pub fn capture(_sink: &mut Sink, _paths: &[PathBuf]) -> Result<(), String> {
		Err("cameras only work on Linux so far".into())
	}
}

#[cfg(target_os = "linux")]
mod device {
	use std::{
		io,
		path::PathBuf,
		time::{Duration, Instant},
	};

	use v4l::{
		Device, Format, FourCC,
		buffer::Type,
		capability::Flags,
		io::{mmap::Stream, traits::CaptureStream},
		video::{Capture, capture::Parameters},
	};

	use super::{super::capture::FRAMES_PER_SECOND, Sink, jpeg_to_i420, yuyv_to_i420};
	use crate::voice::number_names;

	const JPEG: FourCC = FourCC { repr: *b"MJPG" };
	const YUYV: FourCC = FourCC { repr: *b"YUYV" };

	/// The name and the file of each camera. Asking for the name doesn't turn them on.
	pub fn list() -> Vec<(String, PathBuf)> {
		let Ok(devices) = std::fs::read_dir("/dev") else {
			return Vec::new();
		};
		let number = |path: &PathBuf| path.file_name()?.to_str()?.strip_prefix("video")?.parse::<u32>().ok();
		let mut paths: Vec<PathBuf> = (devices.flatten())
			.map(|device| device.path())
			.filter(|path| number(path).is_some())
			.collect();
		paths.sort_by_key(number);

		let cameras = paths.into_iter().filter_map(|path| {
			let device = Device::with_path(&path).ok()?;
			let about = device.query_caps().ok()?;
			// Most cameras have a second file, which has no pictures.
			let has_pictures = about.capabilities.contains(Flags::VIDEO_CAPTURE);
			let has_formats = has_pictures && device.enum_formats().is_ok_and(|formats| !formats.is_empty());
			has_formats.then(|| (about.card.trim().to_owned(), path))
		});
		number_names(cameras.collect())
	}

	/// Someone else uses it.
	const BUSY: i32 = 16;
	/// How long to wait for that to change. The preview needs a moment to stop when a call takes over.
	const PATIENCE: Duration = Duration::from_millis(1500);

	pub fn capture(sink: &mut Sink, paths: &[PathBuf]) -> Result<(), String> {
		let mut error = "there is no camera".to_owned();
		let start = Instant::now();
		for path in paths {
			let opened = loop {
				let opened = open(path);
				let is_busy = opened.as_ref().is_err_and(|e| e.raw_os_error() == Some(BUSY));
				if !is_busy || start.elapsed() > PATIENCE || sink.is_stopped() {
					break opened;
				}
				std::thread::sleep(Duration::from_millis(100));
			};
			let (device, format) = match opened {
				Ok(opened) => opened,
				Err(e) => {
					tracing::info!("Camera {}: {e}", path.display());
					// The first one is the most likely one to be meant.
					if error == "there is no camera" {
						error = explain(&e);
					}
					continue;
				}
			};
			return read(sink, &device, &format).map_err(|e| explain(&e));
		}
		Err(error)
	}

	fn explain(error: &io::Error) -> String {
		match error.raw_os_error() {
			Some(BUSY) => "another program is using the camera".to_owned(),
			_ => error.to_string(),
		}
	}

	fn open(path: &PathBuf) -> io::Result<(Device, Format)> {
		let device = Device::with_path(path)?;
		// Without compression, most cameras are too slow for bigger pictures.
		for (width, height, encoding) in [(1280, 720, JPEG), (640, 480, YUYV)] {
			let format = device.set_format(&Format::new(width, height, encoding))?;
			if format.fourcc == encoding {
				let _ = device.set_params(&Parameters::with_fps(FRAMES_PER_SECOND));
				return Ok((device, format));
			}
		}
		Err(io::Error::other(
			"the camera only has formats that Fluster doesn't know",
		))
	}

	fn read(sink: &mut Sink, device: &Device, format: &Format) -> io::Result<()> {
		let mut stream = Stream::with_buffers(device, Type::VideoCapture, 4)?;
		stream.set_timeout(Duration::from_secs(5));

		while !sink.is_stopped() {
			let (data, metadata) = stream.next()?;
			let data = &data[..data.len().min(metadata.bytesused as usize)];
			let picture = match format.fourcc == JPEG {
				true => jpeg_to_i420(data),
				false => yuyv_to_i420(data, format.width, format.height, format.stride),
			};
			// Broken pictures are normal, especially right at the start.
			if let Some(picture) = picture {
				sink.put(picture);
			}
		}
		Ok(())
	}
}

/// Many cameras leave out the tables that every one of their pictures would have, and expect that they are known.
/// The decoder knows them too, but only uses them if the picture says that it's from a video.
#[cfg(target_os = "linux")]
fn jpeg_to_i420(data: &[u8]) -> Option<I420Buffer> {
	use std::borrow::Cow;

	use image::ImageFormat;
	use livekit::webrtc::native::yuv_helper::abgr_to_i420;

	const START: &[u8] = &[0xff, 0xd8];
	const TABLES: &[u8] = &[0xff, 0xc4];
	const FROM_VIDEO: &[u8] = b"\xff\xe0\x00\x10AVI1\0\0\0\0\0\0\0\0\0\0";

	let rest = data.strip_prefix(START)?;
	let data: Cow<[u8]> = match data.windows(2).any(|marker| marker == TABLES) {
		true => data.into(),
		false => [START, FROM_VIDEO, rest].concat().into(),
	};
	let picture = image::load_from_memory_with_format(&data, ImageFormat::Jpeg)
		.ok()?
		.into_rgba8();

	let (width, height) = picture.dimensions();
	let mut buffer = I420Buffer::new(width, height);
	let (stride_y, stride_u, stride_v) = buffer.strides();
	let (y, u, v) = buffer.data_mut();
	#[rustfmt::skip]
	abgr_to_i420(&picture, width * 4, y, stride_y, u, stride_u, v, stride_v, width as i32, height as i32);
	Some(buffer)
}

/// Two pixels in this format share their colors, and in the result two lines do that too.
#[cfg(target_os = "linux")]
fn yuyv_to_i420(data: &[u8], width: u32, height: u32, stride: u32) -> Option<I420Buffer> {
	let (width, height) = (width as usize & !1, height as usize & !1);
	let stride = (stride as usize).max(width * 2);
	if width == 0 || height == 0 || data.len() < stride * (height - 1) + width * 2 {
		return None;
	}

	let mut buffer = I420Buffer::new(width as u32, height as u32);
	let (stride_y, stride_u, stride_v) = buffer.strides();
	let (y, u, v) = buffer.data_mut();
	for row in 0..height {
		let line = &data[row * stride..][..width * 2];
		let y = &mut y[row * stride_y as usize..][..width];
		for (y, pixel) in y.iter_mut().zip(line.as_chunks::<2>().0) {
			*y = pixel[0];
		}
		if row % 2 == 0 {
			let u = &mut u[row / 2 * stride_u as usize..][..width / 2];
			let v = &mut v[row / 2 * stride_v as usize..][..width / 2];
			for ((u, v), pixels) in u.iter_mut().zip(v).zip(line.as_chunks::<4>().0) {
				(*u, *v) = (pixels[1], pixels[3]);
			}
		}
	}
	Some(buffer)
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
	use livekit::webrtc::video_frame::VideoBuffer;

	use super::*;

	#[test]
	fn uncompressed_pictures() {
		// Two lines with four pixels, and two bytes after each that don't belong to it.
		let data = [
			1, 100, 2, 200, 3, 101, 4, 201, 0, 0, //
			5, 0, 6, 0, 7, 0, 8, 0, 0, 0,
		];
		let buffer = yuyv_to_i420(&data, 4, 2, 10).unwrap();
		let (y, u, v) = buffer.data();
		let stride = buffer.strides().0 as usize;
		assert_eq!((&y[..4], &y[stride..][..4]), (&[1, 2, 3, 4][..], &[5, 6, 7, 8][..]));
		assert_eq!((&u[..2], &v[..2]), (&[100, 101][..], &[200, 201][..]));

		assert!(yuyv_to_i420(&data[..15], 4, 2, 10).is_none());
	}

	#[test]
	fn compressed_pictures() {
		let picture = image::RgbImage::from_pixel(32, 16, image::Rgb([255, 0, 0]));
		let mut data = Vec::new();
		let encoder = image::codecs::jpeg::JpegEncoder::new(&mut data);
		picture.write_with_encoder(encoder).unwrap();

		let check = |data: &[u8]| {
			let buffer = jpeg_to_i420(data).expect("cannot read the picture");
			assert_eq!((buffer.width(), buffer.height()), (32, 16));
			let (y, _, v) = buffer.data();
			assert!(y[0].abs_diff(81) < 4 && v[0].abs_diff(240) < 4, "{} {}", y[0], v[0]);
		};
		check(&data);

		// The same without the tables, as a camera would send it. The encoder uses the usual ones.
		let mut without_tables = data[..2].to_vec();
		let mut position = 2;
		while data[position + 1] != 0xda {
			let length = usize::from(u16::from_be_bytes([data[position + 2], data[position + 3]]));
			let segment = &data[position..position + 2 + length];
			if segment[1] != 0xc4 {
				without_tables.extend_from_slice(segment);
			}
			position += segment.len();
		}
		without_tables.extend_from_slice(&data[position..]);
		assert!(without_tables.len() < data.len());
		check(&without_tables);

		assert!(jpeg_to_i420(b"nonsense").is_none());
	}
}
