// Copyright (C) 2026 CaptionHub Ltd
// SPDX-License-Identifier: MIT

use gst::{glib, prelude::*};

pub mod imp;

glib::wrapper! {
    pub struct RtpTtmlDepay(ObjectSubclass<imp::RtpTtmlDepay>)
        @extends gst_rtp::RTPBaseDepayload, gst::Element, gst::Object;
}

pub fn register(plugin: &gst::Plugin) -> Result<(), glib::BoolError> {
    gst::Element::register(
        Some(plugin),
        "rtpttmldepay",
        gst::Rank::MARGINAL,
        RtpTtmlDepay::static_type(),
    )
}
