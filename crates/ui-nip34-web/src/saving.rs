//! The Releases tab's Download buttons (#385): a click downloads the file
//! its button names, checks its SHA-256 and only then hands it to the
//! browser to save, saying beside the button what happened.
//!
//! The page works without this module: each file also has plain links to
//! its gateways, which check nothing.

use js_sys::Array;
use wasm_bindgen::JsCast;
use wasm_bindgen::closure::Closure;
use web_sys::{Blob, BlobPropertyBag, Document, Element, Event, HtmlElement, Url};

use crate::Error;
use crate::browser::Browser;
use crate::download::{ReleaseFile, VERIFIED, download};

/// What a page says while a file is on its way.
const DOWNLOADING: &str = "Downloading and checking\u{2026}";
/// What a page says when the bytes matched and the browser would not take
/// them.
const NOT_SAVED: &str = "The file's SHA-256 matches, but this browser could not save it.";

/// How long a saved file's `blob:` URL is kept before it is let go.
const KEEP_MS: i32 = 60_000;

/// Listens for clicks on the page's `button[data-download]`s; nothing on a
/// page with none.
pub(crate) fn wire(document: &Document) {
    if !matches!(
        document.query_selector("button[data-download]"),
        Ok(Some(_))
    ) {
        return;
    }
    let page = document.clone();
    let on_click = Closure::<dyn FnMut(Event)>::new(move |event: Event| {
        let Some(button) = event
            .target()
            .and_then(|target| target.dyn_into::<Element>().ok())
            .and_then(|element| element.closest("button[data-download]").ok().flatten())
        else {
            return;
        };
        // One download of a file at a time.
        if button.has_attribute("disabled") {
            return;
        }
        let Some(file) = button
            .get_attribute("data-download")
            .and_then(|text| serde_json::from_str::<ReleaseFile>(&text).ok())
        else {
            return;
        };
        wasm_bindgen_futures::spawn_local(save(page.clone(), button, file));
    });
    let _ = document.add_event_listener_with_callback("click", on_click.as_ref().unchecked_ref());
    // The listener lives as long as the page.
    on_click.forget();
}

/// Downloads `file`, checks it and saves it, saying how it went in the
/// `[data-download-status]` beside `button`.
async fn save(document: Document, button: Element, file: ReleaseFile) {
    let status = button
        .parent_element()
        .and_then(|cell| cell.query_selector("[data-download-status]").ok().flatten());
    let say = |text: &str, result: &str, class: &str| {
        if let Some(status) = &status {
            status.set_text_content(Some(text));
            status.set_class_name(class);
            let _ = status.set_attribute("data-download-status", result);
        }
    };
    let _ = button.set_attribute("disabled", "");
    say(DOWNLOADING, "downloading", "small muted");
    match download(&Browser, &file).await {
        Ok(parts) if hand_over(&document, &parts, &file.name) => {
            say(VERIFIED, "verified", "small added");
        }
        Ok(_) => say(NOT_SAVED, "unsaved", "small removed"),
        Err(refused) => {
            let result = match refused {
                Error::Mismatch => "mismatch",
                Error::NotServed => "not-served",
                Error::Unreachable => "unreachable",
                // `download` ends in one of the three above.
                Error::Oversized | Error::Refused | Error::Failed | Error::Unheld => "failed",
            };
            say(&refused.to_string(), result, "small removed");
        }
    }
    let _ = button.remove_attribute("disabled");
}

/// Gives the checked `parts` to the browser to save as `name`, through a
/// `blob:` link it follows itself. The blob is typed as plain bytes whatever
/// the release says the file is, so the browser never renders it.
fn hand_over(document: &Document, parts: &Array, name: &str) -> bool {
    let options = BlobPropertyBag::new();
    options.set_type("application/octet-stream");
    let Ok(blob) = Blob::new_with_u8_array_sequence_and_options(parts, &options) else {
        return false;
    };
    let Ok(url) = Url::create_object_url_with_blob(&blob) else {
        return false;
    };
    let (Ok(link), Some(body)) = (document.create_element("a"), document.body()) else {
        let _ = Url::revoke_object_url(&url);
        return false;
    };
    let _ = link.set_attribute("href", &url);
    let _ = link.set_attribute("download", name);
    let _ = link.set_attribute("hidden", "");
    let _ = body.append_child(&link);
    if let Some(link) = link.dyn_ref::<HtmlElement>() {
        link.click();
    }
    link.remove();
    // The save reads the URL after the click returns, so it is kept a while.
    let release = Closure::once_into_js(move || {
        let _ = Url::revoke_object_url(&url);
    });
    if let Some(window) = web_sys::window() {
        let _ = window.set_timeout_with_callback_and_timeout_and_arguments_0(
            release.unchecked_ref(),
            KEEP_MS,
        );
    }
    true
}
