// SPDX-License-Identifier: GPL-3.0-or-later
//! COSMIC desktop frontend for chirp-rs.
//!
//! Everything radio-related goes through `chirp-session`. This crate only
//! turns session state into widgets and widget events into session calls.

mod app;
mod bridge;

fn main() -> cosmic::iced::Result {
    let settings = cosmic::app::Settings::default()
        .size(cosmic::iced::Size::new(1280.0, 800.0))
        .size_limits(
            cosmic::iced::Limits::NONE
                .min_width(640.0)
                .min_height(400.0),
        );
    let initial = std::env::args_os().nth(1).map(std::path::PathBuf::from);
    cosmic::app::run::<app::App>(settings, initial)
}
