// Copyright (C) 2026 CaptionHub Ltd
// SPDX-License-Identifier: MIT

use gst::{glib, prelude::*};

pub mod imp;

glib::wrapper! {
    pub struct RtpTtmlPay(ObjectSubclass<imp::RtpTtmlPay>)
        @extends gst_rtp::RTPBasePayload, gst::Element, gst::Object;
}

pub fn register(plugin: &gst::Plugin) -> Result<(), glib::BoolError> {
    gst::Element::register(
        Some(plugin),
        "rtpttmlpay",
        gst::Rank::MARGINAL,
        RtpTtmlPay::static_type(),
    )
}
