//! What pages may only do after the user allows it. Chromium remembers the answers, and litura://permissions shows them.

use crate::{pages::PERMISSIONS, questions, saving::Offer, shell};
use cef::{
    sys::{cef_media_access_permission_types_t as media, cef_permission_request_types_t as prompt},
    *,
};
use std::sync::atomic::{AtomicU64, Ordering};

const MICROPHONE: u32 = media::CEF_MEDIA_PERMISSION_DEVICE_AUDIO_CAPTURE as u32;
const CAMERA: u32 = media::CEF_MEDIA_PERMISSION_DEVICE_VIDEO_CAPTURE as u32;
const DEVICES: [(u32, ContentSettingTypes); 2] =
    [(MICROPHONE, ContentSettingTypes::MEDIASTREAM_MIC), (CAMERA, ContentSettingTypes::MEDIASTREAM_CAMERA)];

static REQUESTS: AtomicU64 = AtomicU64::new(0);

/// Pages can't get anything that isn't listed here.
/// Location is missing because Chromium needs a Google key to find it.
const PROMPTS: [(prompt, &str); 14] = [
    (prompt::CEF_PERMISSION_TYPE_CAMERA_STREAM, "use your camera"),
    (prompt::CEF_PERMISSION_TYPE_MIC_STREAM, "use your microphone"),
    (prompt::CEF_PERMISSION_TYPE_CAMERA_PAN_TILT_ZOOM, "move your camera"),
    (prompt::CEF_PERMISSION_TYPE_NOTIFICATIONS, "show notifications"),
    (prompt::CEF_PERMISSION_TYPE_CLIPBOARD, "see what you copied"),
    (prompt::CEF_PERMISSION_TYPE_MULTIPLE_DOWNLOADS, "download several files"),
    (prompt::CEF_PERMISSION_TYPE_FILE_SYSTEM_ACCESS, "edit files you chose"),
    (prompt::CEF_PERMISSION_TYPE_STORAGE_ACCESS, "use its cookies on this page"),
    (prompt::CEF_PERMISSION_TYPE_TOP_LEVEL_STORAGE_ACCESS, "use its cookies on this page"),
    (prompt::CEF_PERMISSION_TYPE_PROTECTED_MEDIA_IDENTIFIER, "play protected content"),
    (prompt::CEF_PERMISSION_TYPE_MIDI_SYSEX, "control your MIDI devices"),
    (prompt::CEF_PERMISSION_TYPE_LOCAL_FONTS, "see your fonts"),
    (prompt::CEF_PERMISSION_TYPE_LOCAL_NETWORK, "reach devices on your network"),
    (prompt::CEF_PERMISSION_TYPE_LOOPBACK_NETWORK, "reach apps on this computer"),
];

#[derive(Clone)]
enum Callback {
    /// With the profile that remembers the answer.
    Media(MediaAccessCallback, u32, Option<RequestContext>),
    Prompt(PermissionPromptCallback, u64),
    Save(Offer),
}

#[derive(Clone)]
pub struct Request {
    id: u64,
    pub browser: i32,
    pub site: String,
    pub wish: String,
    /// For no and yes.
    pub labels: [&'static str; 2],
    origin: String,
    callback: Callback,
}

impl Request {
    pub fn save(browser: i32, offer: Offer) -> Self {
        let origin = offer.origin().to_owned();
        Self {
            id: REQUESTS.fetch_add(1, Ordering::Relaxed),
            browser,
            site: questions::site(&origin),
            wish: offer.wish(),
            labels: ["Never for This Site", if offer.update { "Update" } else { "Save" }],
            origin,
            callback: Callback::Save(offer),
        }
    }

    /// Whether it outlives the page that it came from.
    pub fn survives(&self) -> bool {
        matches!(&self.callback, Callback::Save(offer) if offer.is_fresh())
    }

    pub fn is_same(&self, other: &Self) -> bool {
        self.id == other.id
    }

    pub fn is_prompt(&self, id: u64) -> bool {
        matches!(self.callback, Callback::Prompt(_, own) if own == id)
    }

    /// Without an answer, the page may ask again.
    pub fn answer(&self, allow: Option<bool>) {
        match &self.callback {
            Callback::Media(callback, wanted, context) => {
                if let (Some(allow), Some(context)) = (allow, context) {
                    remember(context, &self.origin, *wanted, allow);
                }
                if allow == Some(true) { callback.cont(*wanted) } else { callback.cancel() }
            }
            Callback::Prompt(callback, _) => callback.cont(match allow {
                Some(true) => PermissionRequestResult::ACCEPT,
                Some(false) => PermissionRequestResult::DENY,
                None => PermissionRequestResult::DISMISS,
            }),
            Callback::Save(offer) => offer.answer(allow),
        }
    }
}

fn devices(wanted: u32) -> impl Iterator<Item = ContentSettingTypes> {
    DEVICES.into_iter().filter(move |(device, _)| wanted & device != 0).map(|(_, setting)| setting)
}

/// CEF remembers every answer except these.
fn remember(context: &RequestContext, origin: &str, wanted: u32, allow: bool) {
    let origin = CefString::from(origin);
    let value = if allow { ContentSettingValues::ALLOW } else { ContentSettingValues::BLOCK };
    for device in devices(wanted) {
        context.set_content_setting(Some(&origin), Some(&origin), device, value);
    }
}

fn context(browser: &Browser) -> Option<RequestContext> {
    browser.host()?.request_context()
}

fn remembered(context: &RequestContext, origin: &str, wanted: u32) -> Option<bool> {
    // Sharing the screen needs a new answer each time.
    if wanted & !(MICROPHONE | CAMERA) != 0 {
        return None;
    }
    let origin = CefString::from(origin);
    let answers: Vec<_> =
        devices(wanted).map(|device| context.content_setting(Some(&origin), Some(&origin), device)).collect();
    if answers.contains(&ContentSettingValues::BLOCK) {
        return Some(false);
    }
    answers.iter().all(|answer| *answer == ContentSettingValues::ALLOW).then_some(true)
}

/// Whether the site of this address is allowed each of `PERMISSIONS`, or nothing where the default applies.
pub fn of_site(browser: Option<&Browser>, url: &str) -> [Option<bool>; PERMISSIONS.len()] {
    let context = browser.and_then(context);
    let site = CefString::from(url);
    PERMISSIONS.map(|(.., kind)| {
        let context = context.as_ref()?;
        let value = context.content_setting(Some(&site), Some(&site), kind);
        if value == context.content_setting(None, None, kind) {
            return None;
        }
        match value {
            ContentSettingValues::ALLOW => Some(true),
            ContentSettingValues::BLOCK => Some(false),
            _ => None,
        }
    })
}

/// Goes back to the default. The index is that in `PERMISSIONS`.
pub fn reset(browser: &Browser, url: &str, index: usize) {
    let Some(context) = context(browser) else { return };
    let site = CefString::from(url);
    context.set_content_setting(Some(&site), Some(&site), PERMISSIONS[index].3, ContentSettingValues::DEFAULT);
}

fn media_wish(wanted: u32) -> &'static str {
    match wanted {
        MICROPHONE => "use your microphone",
        CAMERA => "use your camera",
        wanted if wanted == MICROPHONE | CAMERA => "use your camera and microphone",
        _ => "see your screen",
    }
}

fn prompt_wish(wanted: u32) -> Option<String> {
    let known = PROMPTS.iter().fold(0, |known, (kind, _)| known | *kind as u32);
    let wishes: Vec<&str> =
        PROMPTS.iter().filter(|(kind, _)| wanted & *kind as u32 != 0).map(|(_, wish)| *wish).collect();
    (wanted & !known == 0 && !wishes.is_empty()).then(|| wishes.join(" and "))
}

fn ask(browser: Option<&mut Browser>, origin: Option<&CefString>, wish: &str, callback: Callback) -> i32 {
    let (Some(browser), Some(origin)) = (browser, origin.map(CefString::to_string)) else { return 0 };
    let wish = format!("Wants to {wish}");
    let id = REQUESTS.fetch_add(1, Ordering::Relaxed);
    let (browser, site, labels) = (browser.identifier(), questions::site(&origin), ["Block", "Allow"]);
    shell::ask(Request { id, browser, site, wish, labels, origin, callback }) as _
}

wrap_permission_handler! {
    pub struct PagePermissions;

    impl PermissionHandler {
        fn on_request_media_access_permission(
            &self,
            browser: Option<&mut Browser>,
            _frame: Option<&mut Frame>,
            requesting_origin: Option<&CefString>,
            requested_permissions: u32,
            callback: Option<&mut MediaAccessCallback>,
        ) -> i32 {
            let Some(callback) = callback else { return 0 };
            let origin = requesting_origin.map(CefString::to_string).unwrap_or_default();
            let context = browser.as_deref().and_then(context);
            match context.as_ref().and_then(|context| remembered(context, &origin, requested_permissions)) {
                Some(true) => callback.cont(requested_permissions),
                Some(false) => callback.cancel(),
                None => {
                    let wish = media_wish(requested_permissions);
                    let callback = Callback::Media(callback.clone(), requested_permissions, context);
                    return ask(browser, requesting_origin, wish, callback);
                }
            }
            1
        }

        fn on_show_permission_prompt(
            &self,
            browser: Option<&mut Browser>,
            prompt_id: u64,
            requesting_origin: Option<&CefString>,
            requested_permissions: u32,
            callback: Option<&mut PermissionPromptCallback>,
        ) -> i32 {
            let Some(callback) = callback else { return 0 };
            let Some(wish) = prompt_wish(requested_permissions) else {
                // Without an answer, the page and its next requests would wait forever.
                callback.cont(PermissionRequestResult::DISMISS);
                return 1;
            };
            ask(browser, requesting_origin, &wish, Callback::Prompt(callback.clone(), prompt_id))
        }

        fn on_dismiss_permission_prompt(
            &self,
            _browser: Option<&mut Browser>,
            prompt_id: u64,
            _result: PermissionRequestResult,
        ) {
            shell::prompt_dismissed(prompt_id);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unknown_permissions_are_not_offered() {
        let (camera, storage) = (prompt::CEF_PERMISSION_TYPE_CAMERA_STREAM as u32, 1 << 29);
        assert_eq!(prompt_wish(camera).as_deref(), Some("use your camera"));
        assert_eq!(prompt_wish(camera | storage), None);
        assert_eq!(prompt_wish(0), None);
    }
}
