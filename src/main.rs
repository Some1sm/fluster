/*
 * Copyright (C) 2026 Speykious <speykious.dev>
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

use std::sync::Arc;

use dioxus_devtools::subsecond;
use image::ImageFormat;
use tracing_subscriber::{
	filter::{LevelFilter, Targets},
	layer::SubscriberExt,
	util::SubscriberInitExt,
};
use uing::glam::Vec2;
use winit::{
	dpi::LogicalSize,
	event_loop::{ControlFlow, EventLoop, EventLoopProxy},
	window::{Icon, Theme, Window, WindowAttributes},
};

use crate::gui::{FlusterApp, MainScene, Scene, Visibility};

mod bots;
mod call;
mod files;
mod gui;
mod net;
mod poke;
mod session;
mod settings;
mod store;
mod voice;

rust_i18n::i18n!("locales", fallback = "en");

const FLUSTER_LOGO_64X64: &[u8] = include_bytes!("../assets/images/fluster-logo-64x64.png");

fn main() {
	let format = tracing_subscriber::fmt::layer().event_format(
		tracing_subscriber::fmt::format()
			.with_ansi(true)
			.with_file(false)
			.with_level(true)
			.with_source_location(false)
			.with_line_number(false)
			.with_thread_names(true)
			.compact(),
	);
	// The last one complains whenever we're done with a device.
	let level = match std::env::var("FLUSTER_LOG").as_deref() {
		Ok("debug") => LevelFilter::DEBUG,
		_ => LevelFilter::INFO,
	};
	let filter = Targets::new()
		.with_default(LevelFilter::INFO)
		.with_target("fluster", level)
		.with_target("pulseaudio", LevelFilter::OFF);
	tracing_subscriber::registry().with(format).with(filter).init();

	if net::instance::show_other() {
		tracing::info!("Fluster runs already, so this one isn't needed.");
		return;
	}
	let start = settings::Settings::load().start;
	let is_hidden = start.is_hidden && start.tray;

	#[cfg(debug_assertions)]
	dioxus_devtools::connect_subsecond();

	subsecond::register_handler(Arc::new(|| {
		println!("refreshing locales");
		rust_i18n::i18n!("locales", fallback = "en");
	}));

	let icon_img = image::load_from_memory_with_format(FLUSTER_LOGO_64X64, ImageFormat::Png).unwrap();
	let width = icon_img.width();
	let height = icon_img.height();

	let event_loop = EventLoop::new().unwrap();
	event_loop.set_control_flow(ControlFlow::Wait);

	let window_attributes = WindowAttributes::default()
		.with_active(true)
		.with_theme(Some(Theme::Light))
		.with_title("Fluster")
		.with_window_icon(Some(Icon::from_rgba(icon_img.into_bytes(), width, height).unwrap()))
		.with_resizable(true)
		.with_inner_size(LogicalSize::new(1280, 720));

	// Desktops find the launcher that a window belongs to, and its icon, with this name.
	#[cfg(target_os = "linux")]
	let window_attributes = {
		use winit::platform::{wayland::WindowAttributesExtWayland, x11::WindowAttributesExtX11};

		let attributes = WindowAttributesExtWayland::with_name(window_attributes, "fluster", "fluster");
		WindowAttributesExtX11::with_name(attributes, "fluster", "fluster")
	};

	let mut app = FlusterApp::new(window_attributes, event_loop.create_proxy(), make_scene, is_hidden);

	event_loop.run_app(&mut app).unwrap();
}

fn make_scene(
	window: Arc<Window>,
	wake: EventLoopProxy<()>,
	visibility: Visibility,
	scale_factor: f32,
	viewport: Vec2,
) -> Box<dyn Scene> {
	Box::new(MainScene::new(window, wake, visibility, scale_factor, viewport))
}
