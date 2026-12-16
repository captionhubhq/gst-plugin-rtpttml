// Copyright (C) 2026 CaptionHub Ltd
// SPDX-License-Identifier: MIT
#![allow(unused_doc_comments)]

/**
 * plugin-rtpttml:
 *
 * RTP payloader and depayloader for TTML documents (RFC 8759), as used by
 * SMPTE ST 2110-43 caption flows.
 */
use gst::glib;

mod depay;
mod framing;
mod pay;
pub mod timing;

#[cfg(test)]
mod tests;

fn plugin_init(plugin: &gst::Plugin) -> Result<(), glib::BoolError> {
    depay::register(plugin)?;
    pay::register(plugin)?;

    Ok(())
}

gst::plugin_define!(
    rtpttml,
    env!("CARGO_PKG_DESCRIPTION"),
    plugin_init,
    concat!(env!("CARGO_PKG_VERSION"), "-", env!("COMMIT_ID")),
    "MIT/X11",
    env!("CARGO_PKG_NAME"),
    env!("CARGO_PKG_NAME"),
    "https://captionhub.com",
    env!("BUILD_REL_DATE")
);
