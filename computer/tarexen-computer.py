#!/usr/bin/env python3
"""TAREXEN Computer - turn any computer into a computer-use machine for TAREXEN's AIs.

Works on Windows, macOS, Linux and Raspberry Pi. TAREXEN's AI can then see the screen and
use the mouse and keyboard (and, only if you allow it, run shell commands).

  1. Install the helpers once:   pip install mss pyautogui pillow
     (Windows needs only Pillow: pip install pillow. Linux needs an X11 desktop; on a Pi use the
      desktop image. macOS: allow Terminal/Python under Screen Recording and Accessibility.)
  2. Run:                         python3 tarexen-computer.py
  3. Copy the TAREXEN-COMPUTER line it prints into TAREXEN > Connect > Computers.

Options:  --name "Living room Pi"   --port 8790   --no-tunnel   --allow-shell   --max-width 1280

Safety: only someone with the printed access code can control this computer. Every action is
printed here. Slam the mouse into a screen corner to stop the AI (fail-safe). Ctrl+C to quit.
The public link uses Cloudflare's free quick tunnels (install `cloudflared`); without it you can
still connect from the same network.
"""
import argparse, base64, io, json, os, platform, re, secrets, shutil, socket, subprocess, sys, threading, time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

VERSION = "1.0"

# ---------------------------------------------------------------- screen capture
try:
    import mss  # fast, cross-platform
except Exception:
    mss = None
try:
    from PIL import Image, ImageGrab
except Exception:
    Image = ImageGrab = None
try:
    import pyautogui
    pyautogui.FAILSAFE = True
    pyautogui.PAUSE = 0.05
except Exception:
    pyautogui = None

WIN = sys.platform == "win32"
if WIN:
    import ctypes
    from ctypes import wintypes
    try:
        ctypes.windll.shcore.SetProcessDpiAwareness(2)
    except Exception:
        try:
            ctypes.windll.user32.SetProcessDPIAware()
        except Exception:
            pass


def grab():
    """Full primary screen as a PIL image plus its (left, top) offset."""
    if mss is not None and Image is not None:
        with mss.mss() as s:
            mon = s.monitors[1]
            shot = s.grab(mon)
            return Image.frombytes("RGB", shot.size, shot.bgra, "raw", "BGRX"), mon["left"], mon["top"]
    if ImageGrab is not None:
        return ImageGrab.grab().convert("RGB"), 0, 0
    if pyautogui is not None:
        return pyautogui.screenshot().convert("RGB"), 0, 0
    raise RuntimeError("No way to take screenshots here. Install: pip install mss pillow")


class Screen:
    """Screenshots are scaled down for the AI; its coordinates are mapped back to the real screen."""
    scale, left, top, width, height = 1.0, 0, 0, 0, 0

    @classmethod
    def shot(cls, max_w):
        img, cls.left, cls.top = grab()
        cls.width, cls.height = img.size
        cls.scale = min(1.0, float(max_w) / img.width)
        if cls.scale < 1.0:
            img = img.resize((int(img.width * cls.scale), int(img.height * cls.scale)), Image.LANCZOS if hasattr(Image, "LANCZOS") else 1)
        buf = io.BytesIO()
        img.save(buf, "JPEG", quality=72)
        return {"image": base64.b64encode(buf.getvalue()).decode(), "mime": "image/jpeg",
                "width": img.width, "height": img.height, "real_width": cls.width, "real_height": cls.height}

    @classmethod
    def real(cls, x, y):
        if not cls.width:
            cls.shot(1280)
        return int(round(float(x) / cls.scale)) + cls.left, int(round(float(y) / cls.scale)) + cls.top


# ---------------------------------------------------------------- input (pyautogui, or plain Windows calls)
KEYS = {"enter": 0x0D, "return": 0x0D, "tab": 0x09, "esc": 0x1B, "escape": 0x1B, "space": 0x20, "backspace": 0x08,
        "delete": 0x2E, "del": 0x2E, "up": 0x26, "down": 0x28, "left": 0x25, "right": 0x27, "home": 0x24, "end": 0x23,
        "pageup": 0x21, "pagedown": 0x22, "ctrl": 0x11, "control": 0x11, "alt": 0x12, "shift": 0x10, "win": 0x5B,
        "cmd": 0x5B, "super": 0x5B, "insert": 0x2D, "printscreen": 0x2C, "capslock": 0x14}
for _i in range(1, 13):
    KEYS["f%d" % _i] = 0x6F + _i


def _win_send_unicode(text):
    INPUT_KEYBOARD, KEYEVENTF_UNICODE, KEYEVENTF_KEYUP = 1, 0x0004, 0x0002

    class KEYBDINPUT(ctypes.Structure):
        _fields_ = [("wVk", wintypes.WORD), ("wScan", wintypes.WORD), ("dwFlags", wintypes.DWORD), ("time", wintypes.DWORD), ("dwExtraInfo", ctypes.c_size_t)]

    class INPUT(ctypes.Structure):
        class _U(ctypes.Union):
            _fields_ = [("ki", KEYBDINPUT), ("pad", ctypes.c_byte * 32)]
        _anonymous_ = ("u",)
        _fields_ = [("type", wintypes.DWORD), ("u", _U)]

    for ch in text:
        code = ord(ch)
        units = [code] if code < 0x10000 else [0xD800 + ((code - 0x10000) >> 10), 0xDC00 + ((code - 0x10000) & 0x3FF)]
        for u in units:
            for flags in (KEYEVENTF_UNICODE, KEYEVENTF_UNICODE | KEYEVENTF_KEYUP):
                inp = INPUT(type=INPUT_KEYBOARD)
                inp.ki = KEYBDINPUT(0, u, flags, 0, 0)
                ctypes.windll.user32.SendInput(1, ctypes.byref(inp), ctypes.sizeof(INPUT))


def do_move(x, y):
    if pyautogui:
        pyautogui.moveTo(x, y, duration=0.15)
    elif WIN:
        ctypes.windll.user32.SetCursorPos(x, y)
    else:
        raise RuntimeError("Mouse control needs pyautogui: pip install pyautogui")


def do_click(x, y, button="left", clicks=1):
    if pyautogui:
        pyautogui.click(x, y, clicks=clicks, interval=0.08, button=button)
        return
    if not WIN:
        raise RuntimeError("Mouse control needs pyautogui: pip install pyautogui")
    do_move(x, y)
    down, up = {"left": (0x02, 0x04), "right": (0x08, 0x10), "middle": (0x20, 0x40)}[button]
    for _ in range(clicks):
        ctypes.windll.user32.mouse_event(down, 0, 0, 0, 0)
        ctypes.windll.user32.mouse_event(up, 0, 0, 0, 0)
        time.sleep(0.08)


def do_drag(x, y, x2, y2):
    if pyautogui:
        pyautogui.moveTo(x, y)
        pyautogui.dragTo(x2, y2, duration=0.4, button="left")
        return
    if not WIN:
        raise RuntimeError("Mouse control needs pyautogui: pip install pyautogui")
    do_move(x, y)
    ctypes.windll.user32.mouse_event(0x02, 0, 0, 0, 0)
    for k in range(1, 11):
        ctypes.windll.user32.SetCursorPos(int(x + (x2 - x) * k / 10), int(y + (y2 - y) * k / 10))
        time.sleep(0.03)
    ctypes.windll.user32.mouse_event(0x04, 0, 0, 0, 0)


def do_scroll(x, y, amount):
    if x is not None:
        do_move(x, y)
    if pyautogui:
        pyautogui.scroll(int(amount) * 100)
    elif WIN:
        ctypes.windll.user32.mouse_event(0x0800, 0, 0, int(amount) * 120, 0)
    else:
        raise RuntimeError("Scrolling needs pyautogui: pip install pyautogui")


def do_type(text):
    if pyautogui and (text.isascii() or not WIN):
        pyautogui.write(text, interval=0.01)
    elif WIN:
        _win_send_unicode(text)
    else:
        raise RuntimeError("Typing needs pyautogui: pip install pyautogui")


def do_key(combo):
    parts = [p.strip().lower() for p in re.split(r"[+ ]", combo) if p.strip()]
    if pyautogui:
        pyautogui.hotkey(*[("command" if p in ("cmd", "super", "win") and sys.platform == "darwin" else ("win" if p in ("cmd", "super") else p)) for p in parts])
        return
    if not WIN:
        raise RuntimeError("Keys need pyautogui: pip install pyautogui")
    vks = []
    for p in parts:
        if p in KEYS:
            vks.append(KEYS[p])
        elif len(p) == 1:
            vks.append(ctypes.windll.user32.VkKeyScanW(ord(p)) & 0xFF)
        else:
            raise RuntimeError("Unknown key: " + p)
    for vk in vks:
        ctypes.windll.user32.keybd_event(vk, 0, 0, 0)
    for vk in reversed(vks):
        ctypes.windll.user32.keybd_event(vk, 0, 2, 0)


def cursor():
    if pyautogui:
        p = pyautogui.position()
        return int(p[0]), int(p[1])
    if WIN:
        pt = wintypes.POINT()
        ctypes.windll.user32.GetCursorPos(ctypes.byref(pt))
        return pt.x, pt.y
    return 0, 0


# ---------------------------------------------------------------- server
class Handler(BaseHTTPRequestHandler):
    server_version = "TAREXEN-Computer/" + VERSION

    def log_message(self, *a):
        pass

    def cors(self):
        self.send_header("Access-Control-Allow-Origin", "*")
        self.send_header("Access-Control-Allow-Headers", "authorization, content-type")
        self.send_header("Access-Control-Allow-Methods", "GET, POST, OPTIONS")
        self.send_header("Access-Control-Allow-Private-Network", "true")

    def reply(self, code, obj):
        body = json.dumps(obj).encode()
        self.send_response(code)
        self.cors()
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def do_OPTIONS(self):
        self.send_response(204)
        self.cors()
        self.end_headers()

    def authed(self):
        got = self.headers.get("Authorization", "")
        return secrets.compare_digest(got, "Bearer " + CFG.token)

    def do_GET(self):
        if not self.authed():
            return self.reply(401, {"ok": False, "error": "wrong access code"})
        if self.path.startswith("/info"):
            try:
                img, _, _ = grab()
                size = list(img.size)
            except Exception as e:
                size = None
            return self.reply(200, {"ok": True, "name": CFG.name, "os": platform.platform(), "machine": platform.machine(),
                                    "screen": size, "shell": CFG.allow_shell, "input": bool(pyautogui) or WIN, "version": VERSION})
        self.reply(404, {"ok": False, "error": "not found"})

    def do_POST(self):
        if not self.authed():
            return self.reply(401, {"ok": False, "error": "wrong access code"})
        try:
            n = int(self.headers.get("Content-Length", "0") or 0)
            a = json.loads(self.rfile.read(n) or b"{}")
            if self.path.startswith("/action"):
                return self.reply(200, act(a))
            if self.path.startswith("/shell"):
                return self.reply(200, shell(a))
            self.reply(404, {"ok": False, "error": "not found"})
        except Exception as e:
            self.reply(200, {"ok": False, "error": str(e)})


def act(a):
    kind = a.get("action", "screenshot")
    if kind != "screenshot":
        print(time.strftime("%H:%M:%S"), "AI:", kind, {k: v for k, v in a.items() if k not in ("action",) and v is not None})
    if kind == "screenshot":
        return dict(ok=True, **Screen.shot(CFG.max_width))
    if not pyautogui and WIN and kind not in ("cursor", "wait"):
        # Same fail-safe as pyautogui: mouse pushed into the top-left corner = stop.
        cx, cy = cursor()
        if cx <= 2 and cy <= 2:
            return {"ok": False, "error": "Stopped: the person at this computer moved the mouse into the corner."}
    if kind == "cursor":
        x, y = cursor()
        return {"ok": True, "x": int((x - Screen.left) * Screen.scale), "y": int((y - Screen.top) * Screen.scale)}
    if kind == "wait":
        time.sleep(min(10.0, float(a.get("seconds", 1))))
    elif kind in ("click", "double_click", "right_click", "middle_click"):
        x, y = Screen.real(a["x"], a["y"])
        do_click(x, y, {"right_click": "right", "middle_click": "middle"}.get(kind, "left"), 2 if kind == "double_click" else 1)
    elif kind == "move":
        do_move(*Screen.real(a["x"], a["y"]))
    elif kind == "drag":
        x, y = Screen.real(a["x"], a["y"])
        x2, y2 = Screen.real(a["x2"], a["y2"])
        do_drag(x, y, x2, y2)
    elif kind == "type":
        do_type(str(a.get("text", "")))
    elif kind == "key":
        do_key(str(a.get("keys", "")))
    elif kind == "scroll":
        x, y = (Screen.real(a["x"], a["y"]) if a.get("x") is not None else (None, None))
        do_scroll(x, y, int(a.get("amount", -3)))
    else:
        return {"ok": False, "error": "unknown action " + kind}
    out = {"ok": True, "done": kind}
    if a.get("screenshot_after", True):
        time.sleep(float(a.get("settle", 0.6)))
        out.update(Screen.shot(CFG.max_width))
    return out


def shell(a):
    if not CFG.allow_shell:
        return {"ok": False, "error": "Shell commands are off on this computer. Restart the helper with --allow-shell to allow them."}
    cmd = str(a.get("command", ""))
    print(time.strftime("%H:%M:%S"), "AI shell:", cmd)
    try:
        p = subprocess.run(cmd, shell=True, capture_output=True, text=True, timeout=min(300, int(a.get("timeout", 60))))
        return {"ok": p.returncode == 0, "exit_code": p.returncode, "stdout": p.stdout[-12000:], "stderr": p.stderr[-4000:]}
    except subprocess.TimeoutExpired:
        return {"ok": False, "error": "timed out"}


def lan_ip():
    try:
        s = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
        s.connect(("192.0.2.1", 80))
        ip = s.getsockname()[0]
        s.close()
        return ip
    except Exception:
        return "127.0.0.1"


def start_tunnel(port):
    exe = shutil.which("cloudflared")
    if not exe:
        print("(no public link: install cloudflared from https://developers.cloudflare.com/cloudflare-one/connections/connect-networks/downloads/ to connect from anywhere)")
        return None
    p = subprocess.Popen([exe, "tunnel", "--url", "http://127.0.0.1:%d" % port, "--no-autoupdate"], stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True)
    deadline = time.time() + 40
    for line in p.stdout:
        m = re.search(r"https://[-a-z0-9]+\.trycloudflare\.com", line)
        if m:
            threading.Thread(target=lambda: [None for _ in p.stdout], daemon=True).start()
            return m.group(0)
        if time.time() > deadline:
            break
    return None


def main():
    global CFG
    ap = argparse.ArgumentParser(description="Let TAREXEN's AI use this computer.")
    ap.add_argument("--name", default=socket.gethostname())
    ap.add_argument("--port", type=int, default=8790)
    ap.add_argument("--no-tunnel", action="store_true")
    ap.add_argument("--allow-shell", action="store_true", help="also let the AI run shell commands")
    ap.add_argument("--max-width", type=int, default=1280, help="screenshot width sent to the AI")
    ap.add_argument("--token", default=os.environ.get("TAREXEN_COMPUTER_TOKEN") or secrets.token_urlsafe(24))
    CFG = ap.parse_args()
    srv = ThreadingHTTPServer(("0.0.0.0", CFG.port), Handler)
    threading.Thread(target=srv.serve_forever, daemon=True).start()
    name = CFG.name.replace(" ", "_")
    print("TAREXEN Computer %s on %s (%s)" % (VERSION, CFG.name, platform.platform()))
    print("Screen: %s   Mouse/keyboard: %s   Shell: %s" % ("yes" if (mss or ImageGrab or pyautogui) else "NO",
          "yes" if (pyautogui or WIN) else "NO (pip install pyautogui)", "allowed" if CFG.allow_shell else "off"))
    print()
    print("Paste ONE of these lines into TAREXEN > Connect > Computers:")
    print("  same network:  TAREXEN-COMPUTER %s http://%s:%d %s" % (name, lan_ip(), CFG.port, CFG.token))
    url = None if CFG.no_tunnel else start_tunnel(CFG.port)
    if url:
        print("  from anywhere: TAREXEN-COMPUTER %s %s %s" % (name, url, CFG.token))
    print()
    print("Keep this window open. Anyone with the code can control this computer, so don't share it.")
    print("Every action shows up below. Move the mouse hard into a corner to stop the AI. Ctrl+C to quit.")
    try:
        while True:
            time.sleep(3600)
    except KeyboardInterrupt:
        print("bye")


CFG = None
if __name__ == "__main__":
    main()
