#!/usr/bin/env python3
"""Sharp picture, window-size and log checks for the Linux window run."""

import os
import sys
from PIL import Image, ImageChops, ImageDraw

# Theme colours from crates/raktar-app/src/theme.rs (Light palette).
LIGHT_BACKGROUND = (247, 247, 248)  # LIGHT_BACKGROUND = 0xF7F7F8
LIGHT_PANEL = (255, 255, 255)       # LIGHT_PANEL = 0xFFFFFF
LIGHT_SIDEBAR = (240, 241, 243)     # LIGHT_SIDEBAR = 0xF0F1F3
LIGHT_BORDER = (216, 218, 223)      # LIGHT_BORDER = 0xD8DADF
LIGHT_FOREGROUND = (31, 35, 40)     # LIGHT_FOREGROUND = 0x1F2328

# Layout dimensions from crates/raktar-app/src/theme.rs.
TOP_BAR_HEIGHT = 36       # TOP_BAR_HEIGHT = 36.0
SIDEBAR_WIDTH = 256       # SIDEBAR_WIDTH = 256.0
WINDOW_MIN_WIDTH = 400    # WINDOW_MIN_WIDTH = 400
WINDOW_MIN_HEIGHT = 360   # WINDOW_MIN_HEIGHT = 360
ERROR_DIALOG_WIDTH = 420  # ERROR_DIALOG_WIDTH = 420.0
ERROR_DIALOG_HEIGHT = 180 # ERROR_DIALOG_HEIGHT = 180.0

COLOR_TOLERANCE = 3
BUTTON_MIN_HEIGHT = 24
BUTTON_MAX_HEIGHT = 50
SIDEBAR_FILL_PRESENT_MIN = 0.80
SIDEBAR_FILL_ABSENT_MAX = 0.10
SIDEBAR_BORDER_PRESENT_MIN = 0.80
SIDEBAR_BORDER_ABSENT_MAX = 0.50
MAIN_BG_PRESENT_MIN = 0.50
HOME_DIFF_MIN_PERCENT = 1.0


def rgb_close(actual, expected, tol=COLOR_TOLERANCE):
    return (
        abs(actual[0] - expected[0]) <= tol
        and abs(actual[1] - expected[1]) <= tol
        and abs(actual[2] - expected[2]) <= tol
    )


def crop_window(image_path, wx, wy, ww, wh):
    if not os.path.isfile(image_path) or os.path.getsize(image_path) == 0:
        raise ValueError(f"missing or empty picture: {image_path}")
    img = Image.open(image_path).convert("RGB")
    iw, ih = img.size
    left = max(0, min(iw, wx))
    top = max(0, min(ih, wy))
    right = max(0, min(iw, wx + ww))
    bottom = max(0, min(ih, wy + wh))
    if right - left < WINDOW_MIN_WIDTH or bottom - top < WINDOW_MIN_HEIGHT:
        raise ValueError(
            f"window crop too small: ({left},{top})-({right},{bottom}) in {iw}x{ih}"
        )
    return img.crop((left, top, right, bottom)), left, top


def count_colors(crop):
    colors = crop.getcolors(maxcolors=512)
    if colors is None:
        return 513, ">512"
    return len(colors), str(len(colors))


def measure_sidebar_metrics(crop):
    w, h = crop.size
    y_top = min(h - 1, TOP_BAR_HEIGHT + 84)
    y_bot = min(h, max(y_top + 10, min(h - 60, 600)))
    x_right = min(w, SIDEBAR_WIDTH - 26)
    sidebar_hits = 0
    total = 0
    for y in range(y_top, y_bot, 10):
        for x in range(20, x_right, 10):
            total += 1
            if rgb_close(crop.getpixel((x, y)), LIGHT_SIDEBAR):
                sidebar_hits += 1
    sidebar_ratio = sidebar_hits / total if total else 0.0

    by_top = min(h - 1, TOP_BAR_HEIGHT + 24)
    by_bot = min(h, max(by_top + 10, min(h - 40, 700)))
    border_rows = list(range(by_top, by_bot, 10))
    max_border = 0.0
    for dx in range(max(0, SIDEBAR_WIDTH - 4), min(w, SIDEBAR_WIDTH + 5)):
        hits = sum(
            1 for y in border_rows if rgb_close(crop.getpixel((dx, y)), LIGHT_BORDER)
        )
        ratio = hits / len(border_rows) if border_rows else 0.0
        if ratio > max_border:
            max_border = ratio
    return sidebar_ratio, max_border


def measure_main_area(crop):
    w, h = crop.size
    x0 = min(w - 1, SIDEBAR_WIDTH + 24)
    x1 = max(x0 + 1, w - 20)
    y0 = min(h - 1, TOP_BAR_HEIGHT + 24)
    y1 = max(y0 + 1, h - 40)
    region = crop.crop((x0, y0, x1, y1))
    bg_hits = 0
    total = 0
    for y in range(0, region.size[1], 10):
        for x in range(0, region.size[0], 10):
            total += 1
            if rgb_close(region.getpixel((x, y)), LIGHT_BACKGROUND):
                bg_hits += 1
    bg_ratio = bg_hits / total if total else 0.0
    unique_count, unique_text = count_colors(region)
    return bg_ratio, unique_count, unique_text


def find_welcome_buttons(crop):
    w, h = crop.size
    cx = w // 2
    lines = []
    y_start = min(h, TOP_BAR_HEIGHT + 114)
    y_end = min(h, 600)
    for y in range(y_start, y_end):
        if not rgb_close(crop.getpixel((cx, y)), LIGHT_BORDER):
            continue
        run = 0
        for dx in range(-100, 101, 10):
            px = cx + dx
            if 0 <= px < w and rgb_close(crop.getpixel((px, y)), LIGHT_BORDER):
                run += 1
        if run >= 18:
            lines.append(y)

    boxes = []
    idx = 0
    while idx + 1 < len(lines):
        top, bottom = lines[idx], lines[idx + 1]
        if BUTTON_MIN_HEIGHT <= (bottom - top) <= BUTTON_MAX_HEIGHT:
            boxes.append((top, bottom))
            idx += 2
        else:
            idx += 1
    return cx, boxes


def measure_window_diff(before_crop, after_crop):
    if before_crop.size != after_crop.size:
        return 100.0, before_crop.size[0] * before_crop.size[1]
    diff = ImageChops.difference(before_crop, after_crop)
    raw = diff.tobytes()
    # LIGHT_SIDEBAR (240, 241, 243) and LIGHT_BACKGROUND (247, 247, 248) differ by 7 on red.
    changed = sum(
        1
        for i in range(0, len(raw), 3)
        if raw[i] > 4 or raw[i + 1] > 4 or raw[i + 2] > 4
    )
    total = before_crop.size[0] * before_crop.size[1]
    pct = (changed * 100.0) / total if total else 0.0
    return pct, changed


def cmd_colors(args):
    crop, _, _ = crop_window(args[0], *(int(v) for v in args[1:5]))
    unique_count, unique_text = count_colors(crop)
    print(f"window_size={crop.size[0]}x{crop.size[1]} unique_colors={unique_text}")
    return 0 if unique_count > 1 else 1


def cmd_window_size(args):
    ww, wh = int(args[0]), int(args[1])
    is_error_size = ww <= ERROR_DIALOG_WIDTH + 40 and wh <= ERROR_DIALOG_HEIGHT + 60
    too_small = ww < WINDOW_MIN_WIDTH or wh < WINDOW_MIN_HEIGHT
    print(f"window_size={ww}x{wh} error_size={is_error_size} too_small={too_small}")
    return 1 if (is_error_size or too_small) else 0


def cmd_logs(args):
    bad_markers = ("event=error_window", "panic location=", "panicked at")
    for path in args:
        if not os.path.isfile(path):
            continue
        with open(path, "r", encoding="utf-8", errors="replace") as handle:
            for lineno, line in enumerate(handle, start=1):
                for marker in bad_markers:
                    if marker in line:
                        print(f"bad_log={path}:{lineno} marker={marker}")
                        return 1
    print("logs_clean=true")
    return 0


def cmd_welcome(args):
    crop, left, top = crop_window(args[0], *(int(v) for v in args[1:5]))
    unique_count, unique_text = count_colors(crop)
    sidebar_ratio, border_ratio = measure_sidebar_metrics(crop)
    cx, boxes = find_welcome_buttons(crop)
    ok = (
        unique_count > 1
        and sidebar_ratio <= SIDEBAR_FILL_ABSENT_MAX
        and border_ratio <= SIDEBAR_BORDER_ABSENT_MAX
        and len(boxes) >= 2
    )
    status = (
        f"welcome_ok={ok} window_size={crop.size[0]}x{crop.size[1]} "
        f"unique_colors={unique_text} sidebar_fill={sidebar_ratio:.2f} "
        f"sidebar_border={border_ratio:.2f} buttons={len(boxes)}"
    )
    print(status, file=sys.stderr)
    if not ok:
        return 1
    btn_top, btn_bottom = boxes[1]
    print(f"{left + cx} {top + (btn_top + btn_bottom) // 2}")
    return 0


def cmd_home(args):
    before_crop, _, _ = crop_window(args[0], *(int(v) for v in args[2:6]))
    after_crop, _, _ = crop_window(args[1], *(int(v) for v in args[2:6]))
    unique_count, unique_text = count_colors(after_crop)
    sidebar_ratio, border_ratio = measure_sidebar_metrics(after_crop)
    bg_ratio, main_colors, main_colors_text = measure_main_area(after_crop)
    diff_pct, changed = measure_window_diff(before_crop, after_crop)
    ok = (
        unique_count > 1
        and sidebar_ratio >= SIDEBAR_FILL_PRESENT_MIN
        and border_ratio >= SIDEBAR_BORDER_PRESENT_MIN
        and bg_ratio >= MAIN_BG_PRESENT_MIN
        and main_colors > 1
        and diff_pct >= HOME_DIFF_MIN_PERCENT
    )
    print(
        f"home_ok={ok} unique_colors={unique_text} sidebar_fill={sidebar_ratio:.2f} "
        f"sidebar_border={border_ratio:.2f} main_bg={bg_ratio:.2f} "
        f"main_colors={main_colors_text} changed_pixels={changed} "
        f"changed_percent={diff_pct:.2f}"
    )
    return 0 if ok else 1


def make_synthetic_images(work_dir):
    os.makedirs(work_dir, exist_ok=True)
    solid_path = os.path.join(work_dir, "solid.png")
    img = Image.new("RGB", (1280, 800), LIGHT_BACKGROUND)
    # Draw colourful openbox bar outside app window crop (y=0..19) to test 1c.
    draw = ImageDraw.Draw(img)
    draw.rectangle([0, 0, 1279, 19], fill=(80, 120, 180))
    draw.line([10, 10, 200, 10], fill=(255, 255, 255))
    img.save(solid_path)

    one_btn_path = os.path.join(work_dir, "one-button.png")
    img1 = Image.new("RGB", (1280, 800), LIGHT_BACKGROUND)
    d1 = ImageDraw.Draw(img1)
    d1.rectangle([300, 260, 850, 296], outline=LIGHT_BORDER, fill=LIGHT_PANEL)
    img1.save(one_btn_path)

    welcome_path = os.path.join(work_dir, "welcome.png")
    imgw = Image.new("RGB", (1280, 800), LIGHT_BACKGROUND)
    dw = ImageDraw.Draw(imgw)
    dw.rectangle([300, 260, 850, 296], outline=LIGHT_BORDER, fill=LIGHT_PANEL)
    dw.rectangle([300, 305, 850, 341], outline=LIGHT_BORDER, fill=LIGHT_PANEL)
    imgw.save(welcome_path)

    no_border_home = os.path.join(work_dir, "home-no-border.png")
    imgh0 = Image.new("RGB", (1280, 800), LIGHT_BACKGROUND)
    dh0 = ImageDraw.Draw(imgh0)
    dh0.rectangle([1, 20 + TOP_BAR_HEIGHT, 1 + SIDEBAR_WIDTH - 1, 794], fill=LIGHT_SIDEBAR)
    dh0.rectangle([500, 350, 620, 386], outline=LIGHT_BORDER, fill=LIGHT_PANEL)
    imgh0.save(no_border_home)

    home_path = os.path.join(work_dir, "home.png")
    imgh = imgh0.copy()
    dh = ImageDraw.Draw(imgh)
    dh.line(
        [1 + SIDEBAR_WIDTH - 1, 20 + TOP_BAR_HEIGHT, 1 + SIDEBAR_WIDTH - 1, 794],
        fill=LIGHT_BORDER,
    )
    imgh.save(home_path)
    return solid_path, one_btn_path, welcome_path, no_border_home, home_path


def cmd_self_test(args):
    work_dir = args[0]
    solid, one_btn, welcome, no_border, home = make_synthetic_images(work_dir)
    err_log = os.path.join(work_dir, "err.log")
    panic_log = os.path.join(work_dir, "panic.log")
    ok_log = os.path.join(work_dir, "ok.log")
    with open(err_log, "w", encoding="utf-8") as handle:
        handle.write("2026-12-25T10:00:00.000000Z event=error_window origin=startup\n")
    with open(panic_log, "w", encoding="utf-8") as handle:
        handle.write("2026-12-25T10:00:00.000000Z panic location=src/main.rs:10:1 text=boom\n")
    with open(ok_log, "w", encoding="utf-8") as handle:
        handle.write('{"event":"server_ready","message":"server is ready"}\n')

    geom = ["1", "20", "1100", "775"]
    checks = [
        ("1b_error_window_size_fails", cmd_window_size(["420", "180"]) != 0),
        ("1b_main_window_size_passes", cmd_window_size(["1100", "775"]) == 0),
        ("1b_error_window_log_fails", cmd_logs([err_log]) != 0),
        ("1b_panic_log_fails", cmd_logs([panic_log]) != 0),
        ("1b_clean_log_passes", cmd_logs([ok_log]) == 0),
        ("1c_solid_window_with_bar_fails", cmd_colors([solid] + geom) != 0),
        ("1d_zero_button_welcome_fails", cmd_welcome([solid] + geom) != 0),
        ("1d_one_button_welcome_fails", cmd_welcome([one_btn] + geom) != 0),
        ("1d_two_button_welcome_passes", cmd_welcome([welcome] + geom) == 0),
        ("1e_welcome_as_home_fails", cmd_home([welcome, welcome] + geom) != 0),
        ("1e_solid_as_home_fails", cmd_home([welcome, solid] + geom) != 0),
        ("1e_no_border_as_home_fails", cmd_home([welcome, no_border] + geom) != 0),
        ("1e_home_as_welcome_fails", cmd_welcome([home] + geom) != 0),
        ("1e_valid_home_passes", cmd_home([welcome, home] + geom) == 0),
    ]
    failed = [name for name, passed in checks if not passed]
    for name, passed in checks:
        print(f"self_test {name}={'PASS' if passed else 'FAIL'}")
    return 1 if failed else 0


def main():
    if len(sys.argv) < 2:
        print("usage: check_views.py <subcommand> ...", file=sys.stderr)
        return 2
    sub = sys.argv[1]
    dispatch = {
        "colors": cmd_colors,
        "window-size": cmd_window_size,
        "logs": cmd_logs,
        "welcome": cmd_welcome,
        "home": cmd_home,
        "self-test": cmd_self_test,
    }
    fn = dispatch.get(sub)
    if fn is None:
        print(f"unknown subcommand: {sub}", file=sys.stderr)
        return 2
    try:
        return fn(sys.argv[2:])
    except ValueError as err:
        print(f"check_error={err}", file=sys.stderr)
        return 1


if __name__ == "__main__":
    sys.exit(main())
