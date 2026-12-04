//! TAREXEN for Windows.
//!
//! The whole TAREXEN web app (free edition, including its Rust/WebAssembly engine) is compiled
//! into this executable and served to a WebView2 window from a private https address, so
//! saved chats, IndexedDB, downloads and file pickers all work like in a browser.
//! Links to other sites open in your normal browser.
#![windows_subsystem = "windows"]

use std::borrow::Cow;
use tao::{
    dpi::LogicalSize,
    event::{Event, WindowEvent},
    event_loop::{ControlFlow, EventLoop},
    window::{Icon, WindowBuilder},
};
use wry::{http::Response, NewWindowFeatures, NewWindowResponse, WebContext, WebViewBuilder, WebViewBuilderExtWindows};

const APP_HTML: &str = include_str!("../../dist/free/TAREXEN.html");
const ICON_PNG: &[u8] = include_bytes!("../icon-256.png");
const APP_HOST: &str = "tarexen.localhost";

fn window_icon() -> Option<Icon> {
    let decoder = png::Decoder::new(std::io::Cursor::new(ICON_PNG));
    let mut reader = decoder.read_info().ok()?;
    let mut buf = vec![0; reader.output_buffer_size()?];
    let info = reader.next_frame(&mut buf).ok()?;
    let rgba = match info.color_type {
        png::ColorType::Rgba => buf[..info.buffer_size()].to_vec(),
        png::ColorType::Rgb => buf[..info.buffer_size()].chunks(3).flat_map(|p| [p[0], p[1], p[2], 255]).collect(),
        _ => return None,
    };
    Icon::from_rgba(rgba, info.width, info.height).ok()
}

fn open_in_browser(url: &str) {
    if url.starts_with("http://") || url.starts_with("https://") || url.starts_with("mailto:") {
        let _ = std::process::Command::new("rundll32").args(["url.dll,FileProtocolHandler", url]).spawn();
    }
}

fn is_app_url(url: &str) -> bool {
    url.contains(APP_HOST) || url.starts_with("tarexen:") || url.starts_with("about:") || url.starts_with("blob:") || url.starts_with("data:")
}

/// TAREXEN Code can turn any project into a Windows app: it appends the project's HTML to a
/// copy of this .exe as  [html][title][u32 title_len][u64 html_len]["TXPAYLD1"].
fn attached_app() -> Option<(String, String)> {
    let bytes = std::fs::read(std::env::current_exe().ok()?).ok()?;
    let n = bytes.len();
    if n < 20 || &bytes[n - 8..] != b"TXPAYLD1" {
        return None;
    }
    let html_len = u64::from_le_bytes(bytes[n - 16..n - 8].try_into().ok()?) as usize;
    let title_len = u32::from_le_bytes(bytes[n - 20..n - 16].try_into().ok()?) as usize;
    let title_start = n.checked_sub(20 + title_len)?;
    let html_start = title_start.checked_sub(html_len)?;
    let title = String::from_utf8(bytes[title_start..n - 20].to_vec()).ok()?;
    let html = String::from_utf8(bytes[html_start..title_start].to_vec()).ok()?;
    Some((title, html))
}

fn main() -> wry::Result<()> {
    let attached = attached_app();
    let title = attached.as_ref().map(|a| a.0.clone()).unwrap_or_else(|| "TAREXEN".into());
    let html: &'static str = match attached {
        Some((_, h)) => Box::leak(h.into_boxed_str()),
        None => APP_HTML,
    };
    let event_loop = EventLoop::new();
    let window = WindowBuilder::new()
        .with_title(&title)
        .with_inner_size(LogicalSize::new(1280.0, 840.0))
        .with_min_inner_size(LogicalSize::new(380.0, 520.0))
        .with_window_icon(window_icon())
        .build(&event_loop)
        .expect("could not open a window");

    // Keep TAREXEN's saved data in %LOCALAPPDATA%\TAREXEN.
    let folder: String = if title == "TAREXEN" { "TAREXEN".into() } else { format!("TAREXEN Apps\\{}", title.chars().filter(|c| c.is_alphanumeric() || *c == ' ' || *c == '-').collect::<String>()) };
    let data_dir = std::env::var("LOCALAPPDATA").map(|d| std::path::PathBuf::from(d).join(folder)).ok();
    let mut context = WebContext::new(data_dir);

    let _webview = WebViewBuilder::new_with_web_context(&mut context)
        .with_https_scheme(true)
        .with_custom_protocol("tarexen".into(), move |_id, _request| {
            Response::builder()
                .header("Content-Type", "text/html; charset=utf-8")
                .header("Cache-Control", "no-store")
                .body(Cow::Borrowed(html.as_bytes()))
                .unwrap()
        })
        .with_url("tarexen://localhost/")
        .with_navigation_handler(|url: String| {
            if is_app_url(&url) {
                true
            } else {
                open_in_browser(&url);
                false
            }
        })
        .with_new_window_req_handler(|url: String, _features: NewWindowFeatures| {
            open_in_browser(&url);
            NewWindowResponse::Deny
        })
        .build(&window)?;

    event_loop.run(move |event, _, control_flow| {
        *control_flow = ControlFlow::Wait;
        if let Event::WindowEvent { event: WindowEvent::CloseRequested, .. } = event {
            *control_flow = ControlFlow::Exit;
        }
    });
}
