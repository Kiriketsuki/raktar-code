"""Own the display, packaged app and server for one Linux proof."""

from contextlib import ExitStack
import ctypes
import os
from pathlib import Path
import re
import select
import shutil
import signal
import subprocess
import time

from check_assets import plain_path


DISPLAY_TIMEOUT = 10
WINDOW_TIMEOUT = 60
READY_TIMEOUT = 30
CLOSE_TIMEOUT = 15
COMMAND_TIMEOUT = 10
POLL_INTERVAL = 0.1
KEY_DELAY_MS = "120"
PR_SET_CHILD_SUBREAPER = 36
READY = re.compile(rb'"event"\s*:\s*"server_ready"|"message"\s*:\s*"server is ready"')
SERVER_LOG = "server-log-*.log"
MANAGER_READY = "_RAKTAR_PROOF_READY"


def own_descendants():
    # Linux reparents a detached server here even if it left the app process group.
    libc = ctypes.CDLL(None, use_errno=True)
    if libc.prctl(PR_SET_CHILD_SUBREAPER, 1, 0, 0, 0) != 0:
        raise OSError(ctypes.get_errno(), "Cannot supervise the packaged server.")


def remaining_children(exclude):
    children = Path(f"/proc/self/task/{os.getpid()}/children").read_text().split()
    for pid in set(map(int, children)) - exclude:
        if os.waitpid(pid, os.WNOHANG)[0] == 0:
            yield pid


def stop_descendants():
    deadline = time.monotonic() + CLOSE_TIMEOUT
    while children := list(remaining_children(set())):
        for pid in children:
            os.kill(pid, signal.SIGKILL)
        if time.monotonic() >= deadline:
            raise RuntimeError("Cannot stop all proof processes.")
        time.sleep(POLL_INTERVAL)


def stop_group(process):
    try:
        os.killpg(process.pid, signal.SIGTERM)
    except ProcessLookupError:
        # A process group disappears when its last process exits.
        process.wait(timeout=CLOSE_TIMEOUT)
        return
    try:
        process.wait(timeout=2)
    except subprocess.TimeoutExpired:
        os.killpg(process.pid, signal.SIGKILL)
        process.wait(timeout=CLOSE_TIMEOUT)


def session_environment(work):
    values = os.environ.copy()
    for key in ("WAYLAND_DISPLAY", "DBUS_SESSION_BUS_ADDRESS", "XAUTHORITY", "SESSION_MANAGER"):
        values.pop(key, None)
    values["XDG_SESSION_TYPE"] = "x11"
    for key, name in (("HOME", "home"), ("XDG_RUNTIME_DIR", "runtime"), ("XDG_DATA_HOME", "data"),
                      ("XDG_CACHE_HOME", "cache"), ("XDG_CONFIG_HOME", "config"), ("XDG_STATE_HOME", "state")):
        folder = work / name
        folder.mkdir(mode=0o700)
        values[key] = str(folder)
    return values


def window_geometry(text):
    fields = dict(line.split("=", 1) for line in text.splitlines() if "=" in line)
    values = []
    for key in ("X", "Y", "WIDTH", "HEIGHT"):
        value = int(fields.get(key, ""))
        if key in ("X", "Y"):
            valid = -(1 << 31) <= value < 1 << 31
        else:
            valid = 0 < value < 1 << 32
        if not valid:
            raise ValueError(f"Invalid {key} from xdotool.")
        values.append(str(value))
    return values


class Session:
    def __init__(self, args, logs, summary):
        self.args = args
        self.logs = logs
        self.summary = summary
        self.env = session_environment(args.work_dir)
        self.server_logs = Path(self.env["XDG_DATA_HOME"]) / "raktar-code/logs"
        self.processes = []
        self.check_bin = args.check_bin.absolute()

    def start(self, stack, name, command, *, pipe=False):
        log = stack.enter_context((self.logs / f"{name}.log").open("wb"))
        process = subprocess.Popen(command, env=self.env, cwd=self.args.work_dir, start_new_session=True,
                                   stdout=subprocess.PIPE if pipe else log, stderr=log)
        stack.callback(stop_group, process)
        self.processes.append((name, process))
        if pipe:
            stack.enter_context(process.stdout)
        return process

    def require_running(self):
        for name, process in self.processes:
            if process.poll() is not None:
                raise RuntimeError(f"{name} exited early with code {process.returncode}.")

    def wait_for(self, probe, timeout, message):
        deadline = time.monotonic() + timeout
        while time.monotonic() < deadline:
            self.require_running()
            value = probe()
            if value:
                return value
            time.sleep(POLL_INTERVAL)
        raise RuntimeError(message)

    def command(self, *args, search=False):
        result = subprocess.run(args, capture_output=True, text=True, timeout=COMMAND_TIMEOUT,
                                cwd=self.args.work_dir, env=self.env)
        if result.returncode and not (search and result.returncode == 1):
            raise RuntimeError(f"{args[0]} failed with code {result.returncode}. {result.stderr.strip()}")
        return result.stdout.strip() if not result.returncode else ""

    def check(self, name, *args):
        result = subprocess.run([self.check_bin, name, *args], capture_output=True, text=True,
                                timeout=COMMAND_TIMEOUT, env=self.env, cwd=self.args.work_dir)
        (self.logs / f"{name}.log").write_text(result.stdout + result.stderr, encoding="utf-8")
        if result.returncode:
            raise RuntimeError(f"{name} failed with code {result.returncode}.")
        report = result.stderr.partition("\n")[0] if name == "welcome" else result.stdout.strip()
        if not report:
            raise RuntimeError(f"Missing report from {name}.")
        self.summary.append(f"- {report}")

    def display(self, stack):
        command = ["Xvfb", "-displayfd", "1", "-screen", "0", "1440x900x24", "-nolisten", "tcp"]
        server = self.start(stack, "Xvfb", command, pipe=True)
        if not select.select([server.stdout], [], [], DISPLAY_TIMEOUT)[0]:
            raise RuntimeError("Xvfb did not start.")
        number = os.read(server.stdout.fileno(), 32).strip()
        if not number.isdigit():
            raise RuntimeError("Xvfb did not select a display.")
        self.env["DISPLAY"] = ":" + number.decode("ascii")
        # Openbox publishes its window list before it can handle the first map request.
        signal_ready = f"xprop -root -f {MANAGER_READY} 32c -set {MANAGER_READY} 1"
        self.start(stack, "openbox", ["openbox", "--sm-disable", "--startup", signal_ready])
        self.wait_for(self.manager_ready, DISPLAY_TIMEOUT, "Openbox did not start.")

    def manager_ready(self):
        props = self.command("xprop", "-root", MANAGER_READY)
        return f"{MANAGER_READY}(CARDINAL) = 1" in props.splitlines()

    def find_window(self):
        result = self.command("xdotool", "search", "--onlyvisible", "--pid", str(self.app.pid), search=True)
        if result:
            window = result.splitlines()[0]
            if not window.isdecimal() or int(window) == 0:
                raise ValueError("Invalid window ID from xdotool.")
            return window
        return None

    def log_files(self):
        if not self.server_logs.exists():
            return
        plain_path(self.server_logs, directory=True)
        for path in self.server_logs.iterdir():
            if not path.is_file() or path.is_symlink():
                raise ValueError(f"Invalid server log {path.name}.")
            yield path

    def server_ready(self):
        for path in self.log_files():
            if path.match(SERVER_LOG):
                with path.open("rb") as log:
                    if any(READY.search(line) for line in log):
                        return True
        return False

    def save_logs(self):
        destination = self.logs / "server"
        destination.mkdir()
        for path in self.log_files():
            shutil.copyfile(path, destination / path.name)

    def check_logs(self):
        files = sorted((self.logs / "server").iterdir())
        if not any(path.match(SERVER_LOG) and path.stat().st_size for path in files):
            raise RuntimeError("Missing server log after shutdown.")
        self.check("logs", self.logs / "app.log", *files)

    def close(self, window):
        self.require_running()
        # Some xdotool versions only support a graceful close through the window manager.
        if "windowquit" in self.command("xdotool", "help").split():
            self.command("xdotool", "windowquit", window)
        else:
            self.command("xdotool", "windowactivate", "--sync", window)
            self.command("xdotool", "key", "--clearmodifiers", "--delay", KEY_DELAY_MS, "Alt_L+F4")
        code = self.app.wait(timeout=CLOSE_TIMEOUT)
        if code != 0:
            raise RuntimeError(f"The packaged app exited with code {code}.")
        display_pids = {process.pid for _, process in self.processes}
        if list(remaining_children(display_pids)):
            raise RuntimeError("The app left a server or another child process after close.")
        self.summary.append("- The app exited with code zero and left no server.")

    def run(self):
        own_descendants()
        with ExitStack() as stack:
            stack.callback(stop_descendants)
            self.display(stack)
            self.app = self.start(stack, "app", [self.args.app_dir.absolute() / "raktar"])
            window = self.wait_for(self.find_window, WINDOW_TIMEOUT, "No packaged app window appeared.")
            geometry = window_geometry(self.command("xdotool", "getwindowgeometry", "--shell", window))
            self.check("window-size", *geometry[2:])
            self.wait_for(self.server_ready, READY_TIMEOUT, "The server did not become ready within 30 seconds.")
            self.summary.append("- The local server reported readiness.")
            if self.args.mode == "picture":
                picture = self.args.out_dir / "linux-package-window.png"
                self.command("scrot", "-o", picture)
                plain_path(picture)
                self.check("welcome", picture, *geometry)
                self.check("colors", picture, *geometry)
            self.close(window)
