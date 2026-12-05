# TAREXEN

**One app for every AI you can use — on your phone, in your browser, or on your PC.**
Free and open source (Apache-2.0): use it, change it, build on it, and sell what you make.

TAREXEN is a single HTML file. Open it in any modern browser and it works — no server, no install, no account.
It also comes as an Android app (`TAREXEN.apk`) and a Windows app (`TAREXEN.exe`).

## What it does

- **Every AI in one place** — Claude, ChatGPT, Gemini (free key), OpenRouter, Groq, Dahl/GONKA, your own models on Kaggle's free GPUs (Inkling, Bonsai, Qwen3.6), and local AI (Ollama, LM Studio, llama.cpp, Jan, Chrome's built-in AI). Keys stay on your device.
- **AIs working together** — Solo, Build together, Council, Debate, and a Blind arena that learns which AI *you* like best for each kind of task (the Taste Router).
- **Images, video and speech** — made by ChatGPT or Gemini and shown right in the chat, with download buttons.
- **TAREXEN Code** — a coding workspace on any device: the AI reads, edits (exact edits, nothing silently rewritten), searches, runs and checks your project, you see every change and can undo the AI's turn. Type `@` to pick a tool. Download your project as a **.zip, a single .html, an Android app (.apk) or a Windows app (.exe)** — the APK is built and signed right in the browser.
- **Memory** — like Claude's: named notes (user, feedback, project, reference) every AI shares across chats, loaded smartly for each model's size.
- **Long chats keep working** — set each AI's context window; older turns are summarized automatically. `/context` and `/compact`.
- **Token-saving tools** — only a small set of tools is sent each message; the rest load when needed. Tool output is trimmed in older turns. Claude prompt caching is on.
- **Web lookup for every AI** — search through Gemini + Google Search, ChatGPT or Claude web search, or Brave/Tavily/Exa; read pages even when sites block browsers.
- **AI-made tools** — an AI can write a new tool; it runs only after you approve it, in a sandbox.
- **Usage** — tokens, requests, media and estimated cost for every platform, including Kaggle GPU time.
- **Computer use on any computer** — give the AI its own machine (spare laptop, Raspberry Pi, Mac, Linux box…). Run `computer/tarexen-computer.py` on it (`pip install mss pyautogui pillow`, then `python3 tarexen-computer.py`), paste the line it prints into TAREXEN → Connect → Computers, and any AI that can see images can look at the screen and use the mouse and keyboard. Shell commands only with `--allow-shell`, and TAREXEN asks you before each one. Works from anywhere through a free Cloudflare quick tunnel (`cloudflared`), or on your home network.
- **Resizable layout and full-screen results** — drag the dividers in the Code tab and the sidebar; ⛶ shows the Run result full screen.
- **Plan mode, Library & Recall search, personalization, and more.**

## Built with Rust

The fast parts are written in Rust and compiled to WebAssembly, embedded right in the HTML:

- `core-rs/` — **TAREXEN Recall** (BM25 search over chats, memories and documents) and the **Code workspace** (exact edits, glob, regex grep, diffs, checkpoints, zip import/export).
- `desktop/` — the Windows app (Rust + WebView2). It can also run any project attached to it, which is how "Download as Windows app" works.
- `android/rust/` — the Android app, in Rust (`libtarexen.so`): it sets up the WebView, serves the app, opens links in your browser, saves downloads to the phone and opens the file picker. Android only starts apps through Java, so `android/src` has a few tiny Java classes that hand every call to Rust. No Gradle. Apps made with "Download as Android app" run on the same Rust code.

## Build it yourself

Needs Rust (with `rustup target add wasm32-unknown-unknown aarch64-linux-android`), the Android SDK + NDK (`sdkmanager ndk/29.0.14206865`) + a JDK (for the APK) and Python 3.

```powershell
powershell -File build-all.ps1
```

Outputs go to `dist/`: `free/TAREXEN.html`, `TAREXEN.apk`, `TAREXEN.exe` and a release `.zip`.
The Android release key is created in `%USERPROFILE%\.tarexen\` the first time — keep it private and back it up.

## License

Apache License 2.0 — see `LICENSE`. You may use, modify, redistribute and sell TAREXEN and things you build with it.
