"""Record the installed Ciel through Rune's live window inspector, using only sample data."""

import json
import os
from pathlib import Path
import shutil
import struct
import subprocess
import sys
import tempfile
import time
from contextlib import contextmanager


class Window:
    def __init__(self, process, output):
        self.process = process
        self.output = output
        self.sequence = 0

    def call(self, method, **params):
        self.sequence += 1
        request = dict(jsonrpc="2.0", id=self.sequence, method=method, params=params)
        self.process.stdin.write(json.dumps(request) + "\n")
        self.process.stdin.flush()
        line = self.process.stdout.readline()
        if not line:
            raise RuntimeError(f"Ciel closed during {method}")
        reply = json.loads(line)
        if reply.get("id") != self.sequence or "error" in reply:
            raise RuntimeError(f"{method}: {reply.get('error', 'unexpected reply')}")
        return reply["result"]

    def wait(self, key):
        self.call("wait", key=key, timeout=12)

    def click(self, key):
        self.wait(key)
        self.call("input", type="click", key=key, paced=True)

    def key(self, name, **mods):
        self.call("input", type="key", name=name, **mods)

    def snap(self, name):
        path = self.output / f"{name}.png"
        result = self.call("snap", path=str(path))
        if result["width"] < 800 or result["height"] < 550 or path.stat().st_size < 4096:
            raise RuntimeError(f"Empty or undersized frame: {name}")
        print(f"{name}: {result['width']} × {result['height']} @ {result['scale']}x", flush=True)
        return path

    def native_frame(self, name):
        # Rune captures client pixels. Ask WindowServer separately for the AppKit frame.
        if sys.platform != "darwin":
            return
        helper = Path(__file__).with_name("window.swift")
        target = self.output / f"{name}-appkit.png"
        try:
            number = subprocess.check_output(
                ["swift", helper, str(self.process.pid)], text=True, timeout=45
            ).strip()
            subprocess.run(["screencapture", "-x", "-o", "-l", str(int(number)), target],
                           check=True, timeout=10)
            if target.stat().st_size < 4096:
                raise RuntimeError("empty window")
        except (OSError, ValueError, RuntimeError, subprocess.SubprocessError) as error:
            target.unlink(missing_ok=True)
            print(f"::warning::WindowServer capture unavailable ({error}). See Rune window frames.")


@contextmanager
def launch(binary, project, output, scene, *extra):
    with tempfile.TemporaryDirectory() as private:
        prefs = {"workbench": {"local_pty": True}, "desktop": {"tray": False}}
        (Path(private) / "interface.json").write_text(json.dumps(prefs), encoding="utf-8")
        env = dict(os.environ, CIEL_BENCH=scene, CIEL_BENCH_DIR=private)
        options = ["--scene", scene, "--inspect-socket", "stdin", "--size", "1180x760"]
        if sys.platform == "darwin":
            options.append("--native")
        else:
            # Run the same input sequence offscreen when testing this script from Windows.
            env["RUNE_CPU_FIRST"] = "off"
            options.extend(["--realtime", "--scale", "1"])
        log = output / "render.log"
        with log.open("ab") as stderr, subprocess.Popen(
            [binary, *options, *extra], cwd=project, env=env, stdin=subprocess.PIPE,
            stdout=subprocess.PIPE, stderr=stderr, text=True, encoding="utf-8"
        ) as process:
            window = Window(process, output)
            try:
                window.call("hello")
                if sys.platform == "darwin":
                    window.call("window.foreground", confirm=True)
                window.wait("titlebar")
                try:
                    yield window
                except RuntimeError:
                    if process.poll() is None:
                        window.snap(f"failure-{scene}")
                    raise
                finally:
                    if process.poll() is None:
                        window.call("quit", confirm=True)
                        process.wait(timeout=10)
                if process.returncode:
                    raise RuntimeError(f"Ciel exited with {process.returncode}")
            finally:
                if process.poll() is None:
                    process.kill()


def appearance(window):
    window.key(",", cmd=True)
    window.click("tab-Appearance")
    window.wait("theme-light")


def sample_pixels(path):
    return subprocess.check_output([
        "ffmpeg", "-v", "error", "-i", path, "-vf", "scale=128:80", "-pix_fmt", "rgb24",
        "-frames:v", "1", "-f", "rawvideo", "-",
    ], timeout=10)


def record(window):
    window.wait("model-list")
    window.snap("models")
    window.key("Escape")
    window.call("wait", idle=True)
    window.snap("conversation-dark")
    window.native_frame("dark")
    video = window.output / "interactions.mp4"
    window.call("record.start", path=str(video), fps=24, maxDuration=60, seekable=True)
    # Hold each view long enough to read it in the exported video. Element waits gate actions.
    try:
        for _ in range(2):
            window.click("toggle-sidebar")
            time.sleep(0.75)
        for dy in (480, -480):
            window.call("input", type="wheel", key="timeline", dy=dy)
            time.sleep(0.7)
        appearance(window)
        time.sleep(0.6)
        window.snap("appearance-dark")
        window.click("theme-light")
        time.sleep(0.8)
        window.snap("appearance-light")
        window.click("close-settings")
        window.wait("timeline")
        time.sleep(0.7)
        window.snap("conversation-light")
        window.native_frame("light")
        appearance(window)
        window.click("bg-wallpaper")
        window.wait("appearance-wallpaper-source")
        time.sleep(0.8)
        window.click("close-settings")
        window.wait("timeline")
        time.sleep(0.8)
        window.snap("wallpaper-light")
        appearance(window)
        window.click("theme-dark")
        window.click("close-settings")
        window.wait("timeline")
        time.sleep(0.8)
        window.snap("wallpaper-dark")
    finally:
        summary = window.call("record.stop")
        (window.output / "recording.json").write_text(json.dumps(summary, indent=2))
    if summary["capped"] or summary["frames"] - summary["repeatedFrames"] < 10:
        raise RuntimeError("Incomplete interaction recording")
    subprocess.run(["ffmpeg", "-v", "error", "-xerror", "-i", video, "-f", "null", "-"], check=True)
    for surface in ["conversation", "appearance", "wallpaper"]:
        dark = sample_pixels(window.output / f"{surface}-dark.png")
        light = sample_pixels(window.output / f"{surface}-light.png")
        if sum(light) - sum(dark) < len(dark) * 50:
            raise RuntimeError(f"Theme did not change: {surface}")


def git_diff(window):
    # Native windows scan on startup. The Git button moves when its counts arrive.
    if sys.platform == "darwin":
        window.call("wait", text="visual-check", timeout=12)
    window.click("git-changes")
    window.wait("git-titlebar")
    window.wait("git-files")
    window.call("wait", key="git-files", idle=True, timeout=10)
    item = window.call("find", role="button", label="index.html")["match"]
    x, y, width, height = item["rect"]
    window.call("input", type="click", x=x + width / 2, y=y + height / 2, paced=True)
    window.wait("git-detail")
    window.snap("git-diff")


def workspace(window):
    window.click("project-tree")
    window.click("tree-entry-0")
    window.wait("file-html")
    window.call("wait", idle=True)
    window.snap("file")
    window.click("file-html")
    window.wait("web-page")
    window.call("wait", text="Ciel Studio", timeout=10)
    # Chromium can publish a title before it sends the first composited page.
    deadline = time.monotonic() + 15
    while True:
        path = window.snap("browser")
        pixels = sample_pixels(path)
        mint = sum(abs(r - 214) + abs(g - 242) + abs(b - 232) < 20
                   for r, g, b in struct.iter_unpack("BBB", pixels))
        if mint > 128 * 80 * 0.02:
            break
        if time.monotonic() > deadline:
            raise RuntimeError("Missing sample page background in Chromium frame")
        path.unlink()
    window.click("reader-hide")
    window.click("toggle-terminal")
    window.wait("local-pty")
    window.wait("cwd")
    window.click("terminal-screen")
    status = "$LASTEXITCODE" if sys.platform == "win32" else "$?"
    window.call("input", type="type", text=f"git status --short; exit {status}")
    window.key("Enter")
    window.wait("exit-reason")
    window.call("wait", text="退出码 0", timeout=3)
    window.snap("terminal")


def wallpaper_pixels(path):
    # Sample the sky between the sidebar and the welcome logo, away from controls.
    pixels = sample_pixels(path)
    sky = b"".join(pixels[(y * 128 + 38) * 3:(y * 128 + 64) * 3] for y in range(13, 26))
    if sum(sky) < 12 * len(sky):
        raise RuntimeError(f"Missing video wallpaper in {path.name}")
    return sky


def video_wallpaper(binary, output, project):
    artwork = Path(__file__).resolve().parents[2] / "assets/twilight.png"
    video = project.parent / "pan.mp4"
    subprocess.run([
        "ffmpeg", "-v", "error", "-loop", "1", "-framerate", "24", "-i", artwork,
        "-vf", "crop=1280:720:x='(iw-ow)*t/4':y=(ih-oh)/2", "-t", "4",
        "-c:v", "libx264", "-pix_fmt", "yuv420p", video,
    ], check=True, timeout=60)
    with launch(binary, project, output, "appearance", "--", video) as window:
        window.click("pause")
        window.call("wait", text="继续播放", timeout=5)
        window.click("close-settings")
        window.call("wait", key="welcome-title", idle=True, timeout=10)
        first = wallpaper_pixels(window.snap("video-paused"))
        # Sample across multiple video frames while paused, then after resuming.
        time.sleep(0.5)
        check = window.snap("video-still")
        still = wallpaper_pixels(check)
        if sum(abs(a - b) > 6 for a, b in zip(first, still)) > len(first) * 0.01:
            raise RuntimeError("Video wallpaper moved while paused")
        check.unlink()
        appearance(window)
        window.click("pause")
        window.call("wait", text="暂停视频", timeout=5)
        window.click("close-settings")
        window.wait("welcome-title")
        time.sleep(1)
        second = wallpaper_pixels(window.snap("video-playing"))
        changes = sum(abs(a - b) > 6 for a, b in zip(first, second))
        if changes < len(first) * 0.03:
            raise RuntimeError("Video wallpaper did not advance")


def review(binary, output, project):
    sample = project / "index.html"
    sample.write_text('<title>Ciel Studio</title>\n<h1>Hello, Ciel</h1>\n')
    subprocess.run(["git", "init", "-q", "-b", "visual-check"], cwd=project, check=True)
    subprocess.run(["git", "add", "index.html"], cwd=project, check=True)
    subprocess.run(["git", "-c", "user.name=Ciel", "-c", "user.email=ci@example.invalid",
                    "commit", "-qm", "Create preview"], cwd=project, check=True)
    sample.write_text('''<meta charset="utf-8">
<title>Ciel Studio</title>
<style>
  body { margin: 10%; color: #202020; background: #d6f2e8;
         font: 20px system-ui; }
  h1 { font-size: 3em; letter-spacing: -0.04em; }
</style>
<h1>Ciel Studio</h1>
<p>本地页面预览</p>
''', encoding="utf-8")
    with launch(binary, project, output, "models") as window:
        record(window)
        window.native_frame("wallpaper")
    with launch(binary, project, output, "parts") as window:
        window.call("window.resize", width=840, height=590)
        window.wait("timeline")
        window.snap("parts-compact")
    with launch(binary, project, output, "attachments") as window:
        window.call("wait", key="timeline", idle=True, timeout=10)
        window.snap("attachments")
    with launch(binary, project, output, "navigation") as window:
        window.wait("timeline")
        window.snap("navigation")
        workspace(window)
    with launch(binary, project, output, "conversation") as window:
        git_diff(window)
    video_wallpaper(binary, output, project)


def gallery(output):
    captions = {
        "dark-appkit": "macOS 深色原生窗口", "light-appkit": "macOS 浅色原生窗口",
        "wallpaper-appkit": "macOS 壁纸原生窗口",
        "conversation-dark": "深色会话", "conversation-light": "浅色会话",
        "appearance-dark": "深色外观设置", "appearance-light": "浅色外观设置",
        "wallpaper-dark": "深色壁纸模式", "wallpaper-light": "浅色壁纸模式",
        "video-paused": "动态壁纸已暂停", "video-playing": "动态壁纸恢复播放",
        "models": "模型选择", "parts-compact": "最小窗口中的交互组件",
        "attachments": "多种附件", "navigation": "会话导航",
        "git-diff": "Git 变更", "file": "文件预览",
        "browser": "本地网页", "terminal": "本地终端",
    }
    title = "macOS 窗口验收" if sys.platform == "darwin" else "离屏脚本预演"
    page = f'''<!doctype html><html lang="zh-CN"><meta charset="utf-8">
<meta name="viewport" content="width=device-width,initial-scale=1">
<title>Ciel {title}</title><style>
body {{ margin: 3vw auto; width: 94%; max-width: 1600px; color-scheme: light dark;
        background: Canvas; color: CanvasText; font: 16px system-ui; }}
video {{ display: block; width: 100%; max-width: 1180px; margin: 0 auto 32px; }}
main {{ display: grid; grid-template-columns: repeat(auto-fit,minmax(min(100%,540px),1fr)); gap: 24px; }}
a {{ color: inherit; text-decoration: none; }} img {{ width: 100%; display: block; margin-top: 8px; }}
</style><h1>Ciel {title}</h1>'''
    if (output / "interactions.mp4").exists():
        page += '<video controls muted playsinline src="interactions.mp4"></video>'
    page += '<main>'
    for name, caption in captions.items():
        if (output / f"{name}.png").exists():
            page += f'<a href="{name}.png">{caption}<img src="{name}.png" alt="{caption}"></a>'
    for path in output.glob("failure-*.png"):
        page += f'<a href="{path.name}">操作失败时的窗口<img src="{path.name}" alt="失败现场"></a>'
    (output / "index.html").write_text(page + '</main></html>', encoding="utf-8")


if __name__ == "__main__":
    binary, output = [Path(arg).resolve() for arg in sys.argv[1:]]
    with tempfile.TemporaryDirectory() as folder:
        root = Path(folder).resolve()
        project = root / "CielStudio"
        captures = root / "captures"
        project.mkdir()
        captures.mkdir()
        # Rune allows writes under the system temp directory. Preserve partial captures too.
        try:
            review(binary, captures, project)
        finally:
            gallery(captures)
            shutil.copytree(captures, output, dirs_exist_ok=True)
