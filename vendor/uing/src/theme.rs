//! Internal theme variables.
//!
//! Maybe this module should be a theming abstraction instead... Something to ponder!

// TODO: make a Theme struct?

/// Colors taken from Forgejo's dark theme.
#[rustfmt::skip]
pub mod forgejo_dark {
	// pub const PRIMARY_RED          : u32 = 0xd30000ff;
	pub const PRIMARY_ORANGE       : u32 = 0xff6500ff;
	pub const ORANGE_DARK2         : u32 = 0xb64700ff;
	pub const BG0                  : u32 = 0x000f18ff;
	pub const BG1                  : u32 = 0x101922ff;
	pub const BG_BORDER            : u32 = 0x202a36ff;
	pub const BTN_BG               : u32 = 0x35414fff;
	pub const BTN_BORDER           : u32 = 0x5d6774ff;
	pub const BTN_HOVER_BG         : u32 = 0x495462ff;
	pub const BTN_HOVER_BORDER     : u32 = 0x727b87ff;
	pub const BTN_PRESS_BG         : u32 = 0x232c37ff;
	pub const BTN_PRESS_BORDER     : u32 = 0x354150ff;
	pub const TEXT_FG              : u32 = 0xbfcee0ff;
}
