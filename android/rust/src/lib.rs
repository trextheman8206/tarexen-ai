//! TAREXEN for Android, in Rust.
//!
//! The app is a full-screen WebView showing assets/index.html from a private https address, so storage works like in a
//! browser. This library does all of it: it builds and configures the WebView, serves the app's files, sends other
//! links to the phone's browser, saves downloads (images, zips, apps) to Downloads, and opens the file picker.
//! Android only starts apps through Java classes, so com.tarexen.shell has a few tiny ones that hand every call here.
//! Apps made in TAREXEN Code use the same library with their own index.html.

pub mod logic;

use jni::objects::{JClass, JObject, JObjectArray, JString, JValue};
use jni::sys::{jboolean, jint, jobject, jstring, JNI_FALSE, JNI_TRUE};
use jni::JNIEnv;
use logic::{app_path, base64_decode, is_app_url, mime_for, safe_file_name, HOST, PICK_FILE};

/// Routes blob:/data: downloads (images, zips, files) to TarexenNative.save, which writes them to Downloads.
const DOWNLOAD_JS: &str = "(function(){if(window.__txDl)return;window.__txDl=1;\
function save(a){fetch(a.href).then(function(r){return r.blob()}).then(function(b){var f=new FileReader();\
f.onload=function(){TarexenNative.save(a.getAttribute('download')||'download',b.type||'application/octet-stream',String(f.result).split(',')[1])};f.readAsDataURL(b)})}\
document.addEventListener('click',function(e){var a=e.target.closest&&e.target.closest('a[download]');\
if(a&&/^(blob:|data:)/.test(a.href)){e.preventDefault();save(a)}},true);\
var oc=HTMLAnchorElement.prototype.click;HTMLAnchorElement.prototype.click=function(){\
if(this.hasAttribute('download')&&/^(blob:|data:)/.test(this.href)){save(this);return}return oc.call(this)}})()";

fn log(text: &str) {
    #[cfg(target_os = "android")]
    {
        extern "C" {
            fn __android_log_write(prio: i32, tag: *const std::ffi::c_char, text: *const std::ffi::c_char) -> i32;
        }
        let tag = c"TAREXEN";
        if let Ok(msg) = std::ffi::CString::new(text.replace('\0', " ")) {
            unsafe { __android_log_write(5, tag.as_ptr(), msg.as_ptr()) };
        }
    }
    #[cfg(not(target_os = "android"))]
    eprintln!("TAREXEN: {text}");
}

/// Runs one JNI step; a Java exception is logged and cleared so it can never crash the app, and `fallback` is returned.
fn guard<'l, T>(env: &mut JNIEnv<'l>, fallback: T, step: impl FnOnce(&mut JNIEnv<'l>) -> jni::errors::Result<T>) -> T {
    match step(env) {
        Ok(v) => v,
        Err(e) => {
            if env.exception_check().unwrap_or(false) {
                let _ = env.exception_describe();
                let _ = env.exception_clear();
            }
            log(&format!("{e}"));
            fallback
        }
    }
}

fn bool_arg(v: bool) -> JValue<'static, 'static> {
    JValue::Bool(v as u8)
}

#[no_mangle]
pub extern "system" fn Java_com_tarexen_shell_Rust_onCreate<'l>(mut env: JNIEnv<'l>, _c: JClass<'l>, act: JObject<'l>, state: JObject<'l>) {
    guard(&mut env, (), |env| {
        env.call_method(&act, "requestWindowFeature", "(I)Z", &[JValue::Int(1)])?; // FEATURE_NO_TITLE
        let web = env.new_object("android/webkit/WebView", "(Landroid/content/Context;)V", &[JValue::Object(&act)])?;
        env.set_field(&act, "web", "Landroid/webkit/WebView;", JValue::Object(&web))?;
        // TAREXEN's own dark colour behind TAREXEN; apps made in TAREXEN Code get the usual white page.
        let package: String = {
            let name = env.call_method(&act, "getPackageName", "()Ljava/lang/String;", &[])?.l()?;
            env.get_string(&JString::from(name))?.into()
        };
        let dark = package == "com.tarexen.app";
        let background = JValue::Int(if dark { 0xFF09_0C12_u32 as i32 } else { -1 });
        if !dark {
            // Dark status and navigation bar icons, so they show on the white page (LIGHT_STATUS_BAR | LIGHT_NAVIGATION_BAR).
            let window = env.call_method(&act, "getWindow", "()Landroid/view/Window;", &[])?.l()?;
            let decor = env.call_method(&window, "getDecorView", "()Landroid/view/View;", &[])?.l()?;
            env.call_method(&decor, "setSystemUiVisibility", "(I)V", &[JValue::Int(0x2000 | 0x10)])?;
        }
        env.call_method(&web, "setBackgroundColor", "(I)V", &[background])?;
        // Android 15 draws apps under the status and navigation bars; this layout keeps the app clear of them.
        let frame = env.new_object("android/widget/FrameLayout", "(Landroid/content/Context;)V", &[JValue::Object(&act)])?;
        env.call_method(&frame, "setFitsSystemWindows", "(Z)V", &[bool_arg(true)])?;
        env.call_method(&frame, "setBackgroundColor", "(I)V", &[background])?;
        env.call_method(&frame, "addView", "(Landroid/view/View;)V", &[JValue::Object(&web)])?;
        env.call_method(&act, "setContentView", "(Landroid/view/View;)V", &[JValue::Object(&frame)])?;
        let s = env.call_method(&web, "getSettings", "()Landroid/webkit/WebSettings;", &[])?.l()?;
        for (setter, on) in [
            ("setJavaScriptEnabled", true),
            ("setDomStorageEnabled", true),
            ("setDatabaseEnabled", true),
            ("setMediaPlaybackRequiresUserGesture", false),
            ("setAllowFileAccess", false),
            ("setAllowContentAccess", true),
            ("setLoadWithOverviewMode", true),
            ("setUseWideViewPort", true),
        ] {
            env.call_method(&s, setter, "(Z)V", &[bool_arg(on)])?;
        }
        // MIXED_CONTENT_ALWAYS_ALLOW: lets the app reach a computer-use helper on the home network (http://192.168.x.x).
        env.call_method(&s, "setMixedContentMode", "(I)V", &[JValue::Int(0)])?;
        let bridge = env.new_object("com/tarexen/shell/Bridge", "(Lcom/tarexen/shell/MainActivity;)V", &[JValue::Object(&act)])?;
        let name = env.new_string("TarexenNative")?;
        env.call_method(&web, "addJavascriptInterface", "(Ljava/lang/Object;Ljava/lang/String;)V", &[JValue::Object(&bridge), JValue::Object(&name)])?;
        let client = env.new_object("com/tarexen/shell/Client", "(Lcom/tarexen/shell/MainActivity;)V", &[JValue::Object(&act)])?;
        env.call_method(&web, "setWebViewClient", "(Landroid/webkit/WebViewClient;)V", &[JValue::Object(&client)])?;
        let chrome = env.new_object("com/tarexen/shell/Chrome", "(Lcom/tarexen/shell/MainActivity;)V", &[JValue::Object(&act)])?;
        env.call_method(&web, "setWebChromeClient", "(Landroid/webkit/WebChromeClient;)V", &[JValue::Object(&chrome)])?;
        if !state.is_null() {
            env.call_method(&web, "restoreState", "(Landroid/os/Bundle;)Landroid/webkit/WebBackForwardList;", &[JValue::Object(&state)])?;
        } else {
            let url = env.new_string(format!("https://{HOST}/index.html"))?;
            env.call_method(&web, "loadUrl", "(Ljava/lang/String;)V", &[JValue::Object(&url)])?;
        }
        Ok(())
    })
}

/// The app's own files come from assets/; anything else loads normally.
#[no_mangle]
pub extern "system" fn Java_com_tarexen_shell_Rust_intercept<'l>(mut env: JNIEnv<'l>, _c: JClass<'l>, act: JObject<'l>, url: JString<'l>) -> jobject {
    guard(&mut env, std::ptr::null_mut(), |env| {
        let url: String = env.get_string(&url)?.into();
        let Some(path) = app_path(&url) else { return Ok(std::ptr::null_mut()) };
        let assets = env.call_method(&act, "getAssets", "()Landroid/content/res/AssetManager;", &[])?.l()?;
        let (mime, utf8) = (env.new_string(mime_for(&path))?, env.new_string("utf-8")?);
        let name = env.new_string(path.trim_start_matches('/'))?;
        let opened = env.call_method(&assets, "open", "(Ljava/lang/String;)Ljava/io/InputStream;", &[JValue::Object(&name)]);
        let response = match opened {
            Ok(stream) => {
                let stream = stream.l()?;
                env.new_object(
                    "android/webkit/WebResourceResponse",
                    "(Ljava/lang/String;Ljava/lang/String;Ljava/io/InputStream;)V",
                    &[JValue::Object(&mime), JValue::Object(&utf8), JValue::Object(&stream)],
                )?
            }
            Err(_) => {
                env.exception_clear()?;
                let (plain, reason) = (env.new_string("text/plain")?, env.new_string("Not found")?);
                let none = JObject::null();
                env.new_object(
                    "android/webkit/WebResourceResponse",
                    "(Ljava/lang/String;Ljava/lang/String;ILjava/lang/String;Ljava/util/Map;Ljava/io/InputStream;)V",
                    &[JValue::Object(&plain), JValue::Object(&utf8), JValue::Int(404), JValue::Object(&reason), JValue::Object(&none), JValue::Object(&none)],
                )?
            }
        };
        Ok(response.into_raw())
    })
}

/// Links to other sites open in the phone's browser (or the app that handles them).
#[no_mangle]
pub extern "system" fn Java_com_tarexen_shell_Rust_shouldOverride<'l>(mut env: JNIEnv<'l>, _c: JClass<'l>, act: JObject<'l>, url: JString<'l>) -> jboolean {
    guard(&mut env, JNI_TRUE, |env| {
        let text: String = env.get_string(&url)?.into();
        if is_app_url(&text) {
            return Ok(JNI_FALSE);
        }
        let uri = env.call_static_method("android/net/Uri", "parse", "(Ljava/lang/String;)Landroid/net/Uri;", &[JValue::Object(&url)])?.l()?;
        let action = env.new_string("android.intent.action.VIEW")?;
        let intent = env.new_object("android/content/Intent", "(Ljava/lang/String;Landroid/net/Uri;)V", &[JValue::Object(&action), JValue::Object(&uri)])?;
        if env.call_method(&act, "startActivity", "(Landroid/content/Intent;)V", &[JValue::Object(&intent)]).is_err() {
            env.exception_clear()?; // nothing on the phone can open it
        }
        Ok(JNI_TRUE)
    })
}

#[no_mangle]
pub extern "system" fn Java_com_tarexen_shell_Rust_pageFinished<'l>(mut env: JNIEnv<'l>, _c: JClass<'l>, web: JObject<'l>) {
    guard(&mut env, (), |env| {
        let js = env.new_string(DOWNLOAD_JS)?;
        let none = JObject::null();
        env.call_method(&web, "evaluateJavascript", "(Ljava/lang/String;Landroid/webkit/ValueCallback;)V", &[JValue::Object(&js), JValue::Object(&none)])?;
        Ok(())
    })
}

/// A page asked for a file (attach, import): the phone's picker opens.
#[no_mangle]
pub extern "system" fn Java_com_tarexen_shell_Rust_chooseFile<'l>(mut env: JNIEnv<'l>, _c: JClass<'l>, act: JObject<'l>, callback: JObject<'l>, multiple: jboolean) -> jboolean {
    guard(&mut env, JNI_FALSE, |env| {
        let pending = env.get_field(&act, "pending", "Landroid/webkit/ValueCallback;")?.l()?;
        if !pending.is_null() {
            let none = JObject::null();
            env.call_method(&pending, "onReceiveValue", "(Ljava/lang/Object;)V", &[JValue::Object(&none)])?;
        }
        env.set_field(&act, "pending", "Landroid/webkit/ValueCallback;", JValue::Object(&callback))?;
        let action = env.new_string("android.intent.action.GET_CONTENT")?;
        let intent = env.new_object("android/content/Intent", "(Ljava/lang/String;)V", &[JValue::Object(&action)])?;
        let openable = env.new_string("android.intent.category.OPENABLE")?;
        env.call_method(&intent, "addCategory", "(Ljava/lang/String;)Landroid/content/Intent;", &[JValue::Object(&openable)])?;
        let any = env.new_string("*/*")?;
        env.call_method(&intent, "setType", "(Ljava/lang/String;)Landroid/content/Intent;", &[JValue::Object(&any)])?;
        if multiple != JNI_FALSE {
            let extra = env.new_string("android.intent.extra.ALLOW_MULTIPLE")?;
            env.call_method(&intent, "putExtra", "(Ljava/lang/String;Z)Landroid/content/Intent;", &[JValue::Object(&extra), bool_arg(true)])?;
        }
        let title = env.new_string("Choose a file")?;
        let chooser = env
            .call_static_method("android/content/Intent", "createChooser", "(Landroid/content/Intent;Ljava/lang/CharSequence;)Landroid/content/Intent;", &[JValue::Object(&intent), JValue::Object(&title)])?
            .l()?;
        if env.call_method(&act, "startActivityForResult", "(Landroid/content/Intent;I)V", &[JValue::Object(&chooser), JValue::Int(PICK_FILE)]).is_err() {
            env.exception_clear()?;
            let none = JObject::null();
            env.set_field(&act, "pending", "Landroid/webkit/ValueCallback;", JValue::Object(&none))?;
            return Ok(JNI_FALSE);
        }
        Ok(JNI_TRUE)
    })
}

#[no_mangle]
pub extern "system" fn Java_com_tarexen_shell_Rust_onActivityResult<'l>(mut env: JNIEnv<'l>, _c: JClass<'l>, act: JObject<'l>, request: jint, result: jint, data: JObject<'l>) {
    guard(&mut env, (), |env| {
        if request != PICK_FILE {
            return Ok(());
        }
        let pending = env.get_field(&act, "pending", "Landroid/webkit/ValueCallback;")?.l()?;
        if pending.is_null() {
            return Ok(());
        }
        let mut uris: Vec<JObject> = Vec::new();
        if result == -1 && !data.is_null() {
            let clip = env.call_method(&data, "getClipData", "()Landroid/content/ClipData;", &[])?.l()?;
            if !clip.is_null() {
                let n = env.call_method(&clip, "getItemCount", "()I", &[])?.i()?;
                for k in 0..n {
                    let item = env.call_method(&clip, "getItemAt", "(I)Landroid/content/ClipData$Item;", &[JValue::Int(k)])?.l()?;
                    uris.push(env.call_method(&item, "getUri", "()Landroid/net/Uri;", &[])?.l()?);
                }
            } else {
                let one = env.call_method(&data, "getData", "()Landroid/net/Uri;", &[])?.l()?;
                if !one.is_null() {
                    uris.push(one);
                }
            }
        }
        let answer: JObject = if uris.is_empty() {
            JObject::null()
        } else {
            let array: JObjectArray = env.new_object_array(uris.len() as i32, "android/net/Uri", JObject::null())?;
            for (i, uri) in uris.iter().enumerate() {
                env.set_object_array_element(&array, i as i32, uri)?;
            }
            array.into()
        };
        env.call_method(&pending, "onReceiveValue", "(Ljava/lang/Object;)V", &[JValue::Object(&answer)])?;
        let none = JObject::null();
        env.set_field(&act, "pending", "Landroid/webkit/ValueCallback;", JValue::Object(&none))?;
        Ok(())
    })
}

/// Back goes back inside the app first.
#[no_mangle]
pub extern "system" fn Java_com_tarexen_shell_Rust_onBack<'l>(mut env: JNIEnv<'l>, _c: JClass<'l>, act: JObject<'l>) -> jboolean {
    guard(&mut env, JNI_FALSE, |env| {
        let web = env.get_field(&act, "web", "Landroid/webkit/WebView;")?.l()?;
        if !web.is_null() && env.call_method(&web, "canGoBack", "()Z", &[])?.z()? {
            env.call_method(&web, "goBack", "()V", &[])?;
            return Ok(JNI_TRUE);
        }
        Ok(JNI_FALSE)
    })
}

fn write_download<'l>(env: &mut JNIEnv<'l>, act: &JObject<'l>, name: &str, mime: &str, bytes: &[u8]) -> jni::errors::Result<()> {
    let sdk = env.get_static_field("android/os/Build$VERSION", "SDK_INT", "I")?.i()?;
    let stream = if sdk >= 29 {
        let values = env.new_object("android/content/ContentValues", "()V", &[])?;
        for (key, value) in [("_display_name", name), ("mime_type", mime)] {
            let (k, v) = (env.new_string(key)?, env.new_string(value)?);
            env.call_method(&values, "put", "(Ljava/lang/String;Ljava/lang/String;)V", &[JValue::Object(&k), JValue::Object(&v)])?;
        }
        let resolver = env.call_method(act, "getContentResolver", "()Landroid/content/ContentResolver;", &[])?.l()?;
        let downloads = env.get_static_field("android/provider/MediaStore$Downloads", "EXTERNAL_CONTENT_URI", "Landroid/net/Uri;")?.l()?;
        let uri = env
            .call_method(&resolver, "insert", "(Landroid/net/Uri;Landroid/content/ContentValues;)Landroid/net/Uri;", &[JValue::Object(&downloads), JValue::Object(&values)])?
            .l()?;
        env.call_method(&resolver, "openOutputStream", "(Landroid/net/Uri;)Ljava/io/OutputStream;", &[JValue::Object(&uri)])?.l()?
    } else {
        let folder = env.new_string("Download")?;
        let dir = env.call_method(act, "getExternalFilesDir", "(Ljava/lang/String;)Ljava/io/File;", &[JValue::Object(&folder)])?.l()?;
        let file_name = env.new_string(name)?;
        let file = env.new_object("java/io/File", "(Ljava/io/File;Ljava/lang/String;)V", &[JValue::Object(&dir), JValue::Object(&file_name)])?;
        env.new_object("java/io/FileOutputStream", "(Ljava/io/File;)V", &[JValue::Object(&file)])?
    };
    let data = env.byte_array_from_slice(bytes)?;
    env.call_method(&stream, "write", "([B)V", &[JValue::Object(&data)])?;
    env.call_method(&stream, "close", "()V", &[])?;
    Ok(())
}

/// Saves a download from the page to the phone's Downloads folder. Returns the message to show.
#[no_mangle]
pub extern "system" fn Java_com_tarexen_shell_Rust_save<'l>(mut env: JNIEnv<'l>, _c: JClass<'l>, act: JObject<'l>, name: JString<'l>, mime: JString<'l>, b64: JString<'l>) -> jstring {
    let message = guard(&mut env, "Couldn't save the file".to_string(), |env| {
        let name: String = env.get_string(&name)?.into();
        let mime: String = env.get_string(&mime)?.into();
        let b64: String = env.get_string(&b64)?.into();
        let Some(bytes) = base64_decode(&b64) else { return Ok("Couldn't save: the file was damaged".to_string()) };
        let safe = safe_file_name(&name);
        match write_download(env, &act, &safe, &mime, &bytes) {
            Ok(()) => Ok(format!("Saved to Downloads: {safe}")),
            Err(e) => {
                if env.exception_check()? {
                    env.exception_clear()?;
                }
                Ok(format!("Couldn't save: {e}"))
            }
        }
    });
    env.new_string(message).map(|s| s.into_raw()).unwrap_or(std::ptr::null_mut())
}
