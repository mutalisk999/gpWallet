//! Color palette and design tokens for the dark wallet UI.
//!
//! Semantic pairs (`*_SOFT` background, `*_TEXT` foreground, `*_BORDER` outline)
//! keep badges and notice boxes consistent. `TEXT_FAINT` is tuned to keep at
//! least 4.5:1 contrast on `CARD`, `SURFACE` and `INPUT_BG`.

pub const BG: u32 = 0x0a0e15;
pub const SURFACE: u32 = 0x0f141d;
pub const SIDEBAR: u32 = 0x0c1119;
pub const CARD: u32 = 0x141b26;
pub const CARD_HOVER: u32 = 0x1a2331;
pub const CARD_HOVER_STRONG: u32 = 0x263245;
pub const BORDER: u32 = 0x222d3d;
pub const BORDER_STRONG: u32 = 0x304056;
pub const INPUT_BG: u32 = 0x0c1119;

pub const TEXT: u32 = 0xe8eef5;
pub const TEXT_DIM: u32 = 0xa3b0be;
pub const TEXT_FAINT: u32 = 0x7f8c9c;

pub const ACCENT: u32 = 0x3b82f6;
pub const ACCENT_HOVER: u32 = 0x2563eb;
pub const ACCENT_ACTIVE: u32 = 0x1d4ed8;
pub const ACCENT_SOFT: u32 = 0x172a47;
pub const ACCENT_BORDER: u32 = 0x2f5590;
pub const ACCENT_TEXT: u32 = 0xbcd4ff;

pub const BTC: u32 = 0xf7931a;
pub const BTC_SOFT: u32 = 0x3a2a14;

pub const EVM: u32 = 0x8b7cf6;
pub const EVM_SOFT: u32 = 0x251f45;
pub const EVM_TEXT: u32 = 0xc5bcff;

pub const SOL: u32 = 0x14f195;
pub const SOL_SOFT: u32 = 0x0f322b;
pub const SOL_TEXT: u32 = 0x9ff5d8;

pub const GREEN: u32 = 0x2ea043;
pub const GREEN_SOFT: u32 = 0x13301f;
pub const GREEN_BORDER: u32 = 0x1f5a33;
pub const GREEN_TEXT: u32 = 0x7ee2a8;

pub const DANGER: u32 = 0xd93a3a;
pub const DANGER_HOVER: u32 = 0xe5484d;
pub const DANGER_ACTIVE: u32 = 0xb91c1c;
pub const DANGER_SOFT: u32 = 0x3a1a1a;
pub const DANGER_BORDER: u32 = 0x6e2b2b;
pub const DANGER_TEXT: u32 = 0xffb4ae;

pub const WARN: u32 = 0xd29922;
pub const WARN_SOFT: u32 = 0x362b12;
pub const WARN_BORDER: u32 = 0x6b5520;
pub const WARN_TEXT: u32 = 0xf2cc60;

pub const WHITE: u32 = 0xffffff;

/// Modal backdrop (RGBA: 78% black).
pub const BACKDROP: u32 = 0x000000c7;

/// QR modules painted on the white QR background.
pub const QR_DARK: u32 = 0x000000;

pub const FONT: &str = "Microsoft YaHei UI";
pub const MONO_FONT: &str = "Consolas";
