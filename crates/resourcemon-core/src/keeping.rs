//! For how long saved history can be kept. The app and its background service offer the same choices.

/// Days of one-minute averages. The last one is the default, and the most that charts and questions cover.
pub const TREND_DAYS: [u32; 3] = [1, 3, 7];
/// Days of what programs used. The last one is the default, as above.
pub const USAGE_DAYS: [u32; 3] = [7, 14, 35];
