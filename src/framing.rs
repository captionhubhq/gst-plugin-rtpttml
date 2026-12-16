// Copyright (C) 2026 CaptionHub Ltd
// SPDX-License-Identifier: MIT

//! Rewrites a TTML document so that `ttmlparse` finds it in the buffer.
//!
//! `ttmlparse` (GStreamer 1.24) outputs nothing for a document that lacks an
//! XML declaration, or whose root element is prefixed, as in EBU-TT's
//! `<tt:tt>`. Both are valid TTML. This adds the declaration and gives the
//! root element the default namespace instead of a prefix, which leaves the
//! document's meaning unchanged.

use std::borrow::Cow;

use quick_xml::{
    Reader, Writer,
    events::{BytesDecl, BytesEnd, BytesStart, Event, attributes::Attribute},
};

use crate::timing::Error;

const TTML_NAMESPACE: &str = "http://www.w3.org/ns/ttml";

/// The document with an XML declaration and an unprefixed root element.
pub fn frame_for_ttmlparse(document: &[u8]) -> Result<Vec<u8>, Error> {
    let mut reader = Reader::from_reader(document);
    let mut writer = Writer::new(Vec::with_capacity(document.len() + 64));
    let mut seen_declaration = false;
    let mut seen_root = false;
    let mut prefixed_root: Option<Vec<u8>> = None;
    let mut depth = 0usize;

    loop {
        let event = reader.read_event()?;
        match event {
            Event::Eof => break,
            Event::Decl(_) => {
                seen_declaration = true;
                writer.write_event(event)?;
            }
            Event::Start(ref element) | Event::Empty(ref element) if !seen_root => {
                seen_root = true;
                if !seen_declaration {
                    writer.write_event(Event::Decl(BytesDecl::new("1.0", Some("UTF-8"), None)))?;
                }
                let is_empty = matches!(event, Event::Empty(_));
                let root = unprefixed_root(element)?;
                if root.is_some() {
                    prefixed_root = Some(element.name().as_ref().to_vec());
                }
                let root = root.unwrap_or_else(|| element.to_owned());
                if is_empty {
                    writer.write_event(Event::Empty(root))?;
                } else {
                    depth += 1;
                    writer.write_event(Event::Start(root))?;
                }
            }
            Event::Start(_) => {
                depth += 1;
                writer.write_event(event)?;
            }
            Event::End(ref element) => {
                depth -= 1;
                let is_root_end =
                    depth == 0 && prefixed_root.as_deref() == Some(element.name().as_ref());
                if is_root_end {
                    writer.write_event(Event::End(BytesEnd::new("tt")))?;
                } else {
                    writer.write_event(event)?;
                }
            }
            event => writer.write_event(event)?,
        }
    }

    Ok(writer.into_inner())
}

/// A prefixed root element, such as `<tt:tt xmlns:tt="…">`, renamed to `tt`
/// in the default namespace. `None` when the root has no prefix.
fn unprefixed_root(element: &BytesStart) -> Result<Option<BytesStart<'static>>, Error> {
    let Some(prefix) = element.name().prefix() else {
        return Ok(None);
    };

    let mut has_default_namespace = false;
    let mut prefix_namespace = None;
    for attr in element.attributes() {
        let attr = attr?;
        let key = attr.key.as_ref();
        if key == b"xmlns" {
            has_default_namespace = true;
        } else if attr.key.prefix().is_some_and(|p| p.as_ref() == b"xmlns")
            && attr.key.local_name().as_ref() == prefix.as_ref()
        {
            prefix_namespace = Some(attr.value.into_owned());
        }
    }
    if has_default_namespace {
        // Renaming the root would move it into another namespace.
        return Ok(None);
    }

    let mut root = BytesStart::new("tt");
    root.push_attribute(Attribute {
        key: quick_xml::name::QName(b"xmlns"),
        value: Cow::Owned(prefix_namespace.unwrap_or_else(|| TTML_NAMESPACE.as_bytes().to_vec())),
    });
    for attr in element.attributes() {
        root.push_attribute(attr?);
    }
    Ok(Some(root.into_owned()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn framed(document: &str) -> String {
        String::from_utf8(frame_for_ttmlparse(document.as_bytes()).unwrap()).unwrap()
    }

    #[test]
    fn leaves_an_unprefixed_document_with_a_declaration_alone() {
        let document = r#"<?xml version="1.0" encoding="UTF-8"?><tt xmlns="http://www.w3.org/ns/ttml"><body><p>x</p></body></tt>"#;

        assert_eq!(framed(document), document);
    }

    #[test]
    fn adds_a_declaration() {
        let document = r#"<tt xmlns="http://www.w3.org/ns/ttml"><body/></tt>"#;

        assert_eq!(
            framed(document),
            r#"<?xml version="1.0" encoding="UTF-8"?><tt xmlns="http://www.w3.org/ns/ttml"><body/></tt>"#
        );
    }

    #[test]
    fn unprefixes_an_ebu_tt_root() {
        let document = r#"<tt:tt xmlns:tt="http://www.w3.org/ns/ttml" xml:lang="en"><tt:body><tt:p>x</tt:p></tt:body></tt:tt>"#;

        assert_eq!(
            framed(document),
            concat!(
                r#"<?xml version="1.0" encoding="UTF-8"?>"#,
                r#"<tt xmlns="http://www.w3.org/ns/ttml" xmlns:tt="http://www.w3.org/ns/ttml" xml:lang="en">"#,
                r#"<tt:body><tt:p>x</tt:p></tt:body></tt>"#
            )
        );
    }

    #[test]
    fn keeps_a_prefixed_root_beside_another_default_namespace() {
        let document = r#"<?xml version="1.0"?><tt:tt xmlns:tt="http://www.w3.org/ns/ttml" xmlns="urn:other"><tt:body/></tt:tt>"#;

        assert_eq!(framed(document), document);
    }
}
