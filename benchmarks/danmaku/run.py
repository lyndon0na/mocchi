#!/usr/bin/env python3
"""Run the deterministic Mocchi danmaku rendering benchmarks.

This script is intended to be executed inside the project Toolbox container.
It starts a host Wayland session or a nested KWin virtual 4K120 output, runs
`mocchi --danmaku-benchmark` for a fixed scenario matrix, and stores raw JSON,
CSV summaries, logs, and environment metadata.
"""

from __future__ import annotations

import argparse
import csv
import json
import os
import platform
import re
import shutil
import signal
import statistics
import subprocess
import sys
import tempfile
import time
from pathlib import Path
from typing import Any, Iterable


ROOT = Path(__file__).resolve().parents[2]
DEFAULT_VIDEO = Path("/tmp/mocchi-danmaku-benchmark-1080p24-video-only.mp4")

QUICK_SCENARIOS = [
    ("blank", "empty", 0),
    ("blank", "video", 0),
    ("legacy", "empty", 600),
    ("text", "empty", 600),
    ("new", "empty", 100),
    ("new", "empty", 600),
    ("new", "video", 600),
]

FULL_SCENARIOS = [
    ("blank", "empty", 0),
    ("blank", "solid", 0),
    ("blank", "video", 0),
    ("legacy", "empty", 100),
    ("legacy", "empty", 300),
    ("legacy", "empty", 600),
    ("text", "empty", 100),
    ("text", "empty", 300),
    ("text", "empty", 600),
    ("new", "empty", 100),
    ("new", "empty", 300),
    ("new", "empty", 600),
    ("legacy", "video", 100),
    ("text", "video", 100),
    ("new", "video", 100),
    ("new", "video", 300),
    ("new", "video", 600),
    ("new", "solid", 300),
]


class BenchmarkError(RuntimeError):
    pass


def run_output(command: list[str], env: dict[str, str] | None = None,
               timeout: float = 20.0) -> subprocess.CompletedProcess[str]:
    return subprocess.run(
        command,
        env=env,
        text=True,
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
        timeout=timeout,
        check=False,
    )


def read_kscreen(env: dict[str, str]) -> dict[str, Any]:
    result = run_output(["kscreen-doctor", "-j"], env=env, timeout=8.0)
    if result.returncode != 0:
        raise BenchmarkError(
            f"kscreen-doctor -j failed ({result.returncode}): {result.stderr.strip()}"
        )
    try:
        return json.loads(result.stdout)
    except json.JSONDecodeError as error:
        raise BenchmarkError(f"invalid kscreen-doctor JSON: {error}") from error


def active_mode(kscreen: dict[str, Any]) -> dict[str, Any]:
    for output in kscreen.get("outputs", []):
        if not output.get("enabled"):
            continue
        current_id = str(output.get("currentModeId", ""))
        for mode in output.get("modes", []):
            if str(mode.get("id")) == current_id:
                size = mode.get("size", {})
                return {
                    "output": output.get("name", ""),
                    "width": int(size.get("width", 0)),
                    "height": int(size.get("height", 0)),
                    "refreshRate": float(mode.get("refreshRate", 0.0)),
                    "modeName": mode.get("name", ""),
                }
    raise BenchmarkError("kscreen-doctor reported no enabled output with an active mode")


def mode_matches(mode: dict[str, Any], width: int, height: int, hz: int) -> bool:
    return (
        int(mode["width"]) == width
        and int(mode["height"]) == height
        and abs(float(mode["refreshRate"]) - float(hz)) < 0.5
    )


class HostSession:
    def __init__(self, width: int, height: int, hz: int):
        self.width = width
        self.height = height
        self.hz = hz
        self.id = "host"
        self.env = os.environ.copy()
        self.cleanup_paths: list[Path] = []
        self.metadata: dict[str, Any] = {}

    def __enter__(self) -> "HostSession":
        if not self.env.get("WAYLAND_DISPLAY") and not self.env.get("WAYLAND_SOCKET"):
            raise BenchmarkError("host session has no WAYLAND_DISPLAY or WAYLAND_SOCKET")
        actual = active_mode(read_kscreen(self.env))
        if not mode_matches(actual, self.width, self.height, self.hz):
            raise BenchmarkError(
                "host display does not match requested benchmark mode: "
                f"requested {self.width}x{self.height}@{self.hz}, "
                f"active {actual['width']}x{actual['height']}@"
                f"{actual['refreshRate']:.2f}"
            )
        self.metadata = {
            "id": self.id,
            "virtual": False,
            "compositor": self.env.get("XDG_CURRENT_DESKTOP", "unknown"),
            "requested": {
                "width": self.width,
                "height": self.height,
                "refreshHz": self.hz,
            },
            "actual": actual,
        }
        return self

    def child_env(self) -> dict[str, str]:
        return self.env.copy()

    def __exit__(self, *_: object) -> None:
        for path in self.cleanup_paths:
            shutil.rmtree(path, ignore_errors=True)


class NestedKWinSession:
    def __init__(self, width: int, height: int, hz: int):
        self.width = width
        self.height = height
        self.hz = hz
        self.id = f"virtual-{width}x{height}@{hz}"
        self.runtime_dir = Path(tempfile.mkdtemp(prefix="mocchi-kwin-bench-"))
        self.log_path = self.runtime_dir / "kwin.log"
        self.log_handle = None
        self.process: subprocess.Popen[bytes] | None = None
        self.env: dict[str, str] = {}
        self.metadata: dict[str, Any] = {}

    def __enter__(self) -> "NestedKWinSession":
        os.chmod(self.runtime_dir, 0o700)
        for name in ("cache", "config", "state"):
            (self.runtime_dir / name).mkdir()
        self.env = os.environ.copy()
        self.env.update(
            {
                "XDG_RUNTIME_DIR": str(self.runtime_dir),
                "XDG_CONFIG_HOME": str(self.runtime_dir / "config"),
                "XDG_CACHE_HOME": str(self.runtime_dir / "cache"),
                "XDG_STATE_HOME": str(self.runtime_dir / "state"),
                "WAYLAND_DISPLAY": "wayland-bench",
            }
        )
        self.env.pop("WAYLAND_SOCKET", None)
        self.log_handle = self.log_path.open("wb")
        command = [
            "kwin_wayland",
            "--virtual",
            "--width",
            str(self.width),
            "--height",
            str(self.height),
            "--socket",
            "wayland-bench",
            "--no-lockscreen",
            "--no-global-shortcuts",
            "--no-kactivities",
        ]
        self.process = subprocess.Popen(
            command,
            env=self.env,
            stdout=self.log_handle,
            stderr=subprocess.STDOUT,
            start_new_session=True,
        )
        socket_path = self.runtime_dir / "wayland-bench"
        deadline = time.monotonic() + 15.0
        while time.monotonic() < deadline:
            if self.process.poll() is not None:
                raise BenchmarkError(
                    f"nested KWin exited early ({self.process.returncode}); "
                    f"see {self.log_path}"
                )
            if socket_path.exists():
                try:
                    read_kscreen(self.env)
                    break
                except BenchmarkError:
                    pass
            time.sleep(0.1)
        else:
            raise BenchmarkError(f"nested KWin did not become ready; see {self.log_path}")

        kscreen = read_kscreen(self.env)
        current = active_mode(kscreen)
        if not mode_matches(current, self.width, self.height, self.hz):
            output_name = current["output"]
            hz_code = int(round(self.hz * 1000))
            run_output(
                [
                    "kscreen-doctor",
                    f"output.{output_name}.addCustomMode."
                    f"{self.width}.{self.height}.{hz_code:06d}.full",
                ],
                env=self.env,
                timeout=8.0,
            )
            result = run_output(
                [
                    "kscreen-doctor",
                    f"output.{output_name}.mode.{self.width}x{self.height}@{self.hz}",
                ],
                env=self.env,
                timeout=8.0,
            )
            if result.returncode != 0:
                raise BenchmarkError(
                    f"failed to switch nested output: {result.stderr.strip()}"
                )
            deadline = time.monotonic() + 8.0
            while time.monotonic() < deadline:
                current = active_mode(read_kscreen(self.env))
                if mode_matches(current, self.width, self.height, self.hz):
                    break
                time.sleep(0.1)
        if not mode_matches(active_mode(read_kscreen(self.env)),
                            self.width, self.height, self.hz):
            raise BenchmarkError("nested KWin did not enter the requested display mode")
        time.sleep(0.4)
        actual = active_mode(read_kscreen(self.env))
        self.metadata = {
            "id": self.id,
            "virtual": True,
            "compositor": " ".join(command),
            "requested": {
                "width": self.width,
                "height": self.height,
                "refreshHz": self.hz,
            },
            "actual": actual,
        }
        return self

    def child_env(self) -> dict[str, str]:
        return self.env.copy()

    def __exit__(self, *_: object) -> None:
        if self.process and self.process.poll() is None:
            try:
                os.killpg(self.process.pid, signal.SIGTERM)
                self.process.wait(timeout=5.0)
            except (ProcessLookupError, subprocess.TimeoutExpired):
                try:
                    os.killpg(self.process.pid, signal.SIGKILL)
                except ProcessLookupError:
                    pass
                self.process.wait(timeout=5.0)
        if self.log_handle:
            self.log_handle.close()
        if self.process is not None and not self.metadata:
            print(f"nested KWin log retained at {self.log_path}", file=sys.stderr)
            return
        shutil.rmtree(self.runtime_dir, ignore_errors=True)


def read_text(path: Path) -> str:
    try:
        return path.read_text(encoding="utf-8", errors="replace")
    except OSError:
        return ""


def machine_metadata() -> dict[str, Any]:
    cpu_model = ""
    for line in read_text(Path("/proc/cpuinfo")).splitlines():
        if line.lower().startswith("model name"):
            cpu_model = line.split(":", 1)[1].strip()
            break
    try:
        pci = run_output(["lspci"], timeout=5.0)
        pci_output = pci.stdout
    except (OSError, subprocess.TimeoutExpired):
        pci_output = ""
    gpu_lines = [
        line for line in pci_output.splitlines()
        if re.search(r"VGA compatible controller|3D controller|Display controller", line)
    ]
    versions: dict[str, str] = {}
    for name, command in (
        ("kwin_wayland", ["kwin_wayland", "--version"]),
        ("ffmpeg", ["ffmpeg", "-version"]),
        ("qsb", ["qsb-qt6", "--version"]),
    ):
        try:
            result = run_output(command, timeout=5.0)
            first_line = (result.stdout or result.stderr).splitlines()
            versions[name] = first_line[0].strip() if first_line else ""
        except (OSError, subprocess.TimeoutExpired):
            versions[name] = "unavailable"
    git_head = run_output(["git", "rev-parse", "HEAD"], timeout=5.0)
    git_status = run_output(["git", "status", "--porcelain"], timeout=5.0)
    return {
        "platform": platform.platform(),
        "kernel": platform.release(),
        "cpuModel": cpu_model,
        "logicalCpus": os.cpu_count(),
        "gpuPciDevices": gpu_lines,
        "versions": versions,
        "gitHead": git_head.stdout.strip() if git_head.returncode == 0 else "",
        "worktreeDirty": bool(git_status.stdout.strip()),
    }


def ensure_video(path: Path) -> dict[str, Any]:
    if not path.exists():
        path.parent.mkdir(parents=True, exist_ok=True)
        command = [
            "ffmpeg",
            "-hide_banner",
            "-loglevel",
            "error",
            "-y",
            "-f",
            "lavfi",
            "-i",
            "smptehdbars=size=1920x1080:rate=24",
            "-t",
            "15",
            "-c:v",
            "libx264",
            "-preset",
            "ultrafast",
            "-tune",
            "stillimage",
            "-pix_fmt",
            "yuv420p",
            "-an",
            str(path),
        ]
        result = run_output(command, timeout=120.0)
        if result.returncode != 0:
            raise BenchmarkError(f"ffmpeg video generation failed: {result.stderr.strip()}")
    probe = run_output(
        [
            "ffprobe",
            "-v",
            "error",
            "-select_streams",
            "v:0",
            "-show_entries",
            "stream=codec_name,width,height,avg_frame_rate,duration",
            "-of",
            "json",
            str(path),
        ],
        timeout=15.0,
    )
    if probe.returncode != 0:
        raise BenchmarkError(f"ffprobe failed: {probe.stderr.strip()}")
    streams = json.loads(probe.stdout).get("streams", [])
    if not streams:
        raise BenchmarkError(f"no video stream in {path}")
    stream = streams[0]
    return {
        "path": str(path),
        "bytes": path.stat().st_size,
        "codec": stream.get("codec_name", ""),
        "width": int(stream.get("width", 0)),
        "height": int(stream.get("height", 0)),
        "frameRate": stream.get("avg_frame_rate", ""),
        "duration": float(stream.get("duration", 0.0)),
    }


def parse_scenarios(values: list[str] | None, preset: str) -> list[tuple[str, str, int]]:
    if not values:
        return list(FULL_SCENARIOS if preset == "full" else QUICK_SCENARIOS)
    scenarios: list[tuple[str, str, int]] = []
    for value in values:
        parts = value.split(",")
        if len(parts) != 3:
            raise BenchmarkError(
                f"invalid scenario {value!r}; expected mode,content,tier"
            )
        mode, content, tier_text = parts
        if mode not in {"blank", "legacy", "text", "new"}:
            raise BenchmarkError(f"invalid scenario mode: {mode}")
        if content not in {"empty", "solid", "video"}:
            raise BenchmarkError(f"invalid scenario content: {content}")
        scenarios.append((mode, content, int(tier_text)))
    return scenarios


def run_benchmark(
    binary: Path,
    session: HostSession | NestedKWinSession,
    scenario: tuple[str, str, int],
    repeat: int,
    args: argparse.Namespace,
    video_path: Path,
) -> dict[str, Any]:
    mode, content, tier = scenario
    width = session.width
    height = session.height
    hz = session.hz
    run_name = f"{session.id}__{content}__{mode}__tier{tier:04d}__r{repeat + 1}"
    with tempfile.TemporaryDirectory(prefix="mocchi-bench-app-") as temp_text:
        temp = Path(temp_text)
        env = session.child_env()
        for variable, child in (
            ("XDG_CONFIG_HOME", "config"),
            ("XDG_CACHE_HOME", "cache"),
            ("XDG_STATE_HOME", "state"),
        ):
            directory = temp / child
            directory.mkdir()
            env[variable] = str(directory)
        env["QT_QPA_PLATFORM"] = "wayland"
        env["MOCHI_PIKPAK_DISABLE_AUTH"] = "1"
        output_path = temp / "result.json"
        command = [
            str(binary),
            "--danmaku-benchmark",
            "--bench-mode",
            mode,
            "--bench-content",
            content,
            "--bench-tier",
            str(tier),
            "--bench-width",
            str(width),
            "--bench-height",
            str(height),
            "--bench-hz",
            str(hz),
            "--bench-seconds",
            str(args.seconds),
            "--bench-warmup-ms",
            str(args.warmup_ms),
            "--bench-font-size",
            str(args.font_size),
            "--bench-fullscreen",
            "1",
            "--bench-output",
            str(output_path),
        ]
        if content == "video":
            command.extend(["--bench-video", str(video_path)])
        timeout = args.warmup_ms / 1000.0 + args.seconds + 25.0
        try:
            result = subprocess.run(
                command,
                cwd=ROOT,
                env=env,
                text=True,
                stdout=subprocess.PIPE,
                stderr=subprocess.STDOUT,
                timeout=timeout,
                check=False,
            )
        except subprocess.TimeoutExpired as error:
            raise BenchmarkError(
                f"benchmark timed out: {' '.join(command)}\n{error.stdout or ''}"
            ) from error
        log_text = (
            f"$ {' '.join(command)}\n"
            f"returncode={result.returncode}\n"
            f"{result.stdout or ''}"
        )
        (args.output_dir / "logs" / f"{run_name}.log").write_text(
            log_text, encoding="utf-8"
        )
        if result.returncode != 0:
            raise BenchmarkError(
                f"benchmark exited with {result.returncode}; see "
                f"logs/{run_name}.log"
            )
        if not output_path.exists():
            raise BenchmarkError(
                f"benchmark produced no result JSON; see logs/{run_name}.log"
            )
        raw = json.loads(output_path.read_text(encoding="utf-8"))
    scenario_data = raw.get("scenario", {})
    if scenario_data.get("mode") != mode or scenario_data.get("content") != content:
        raise BenchmarkError(f"unexpected benchmark scenario in {run_name}")
    if int(scenario_data.get("tier", -1)) != tier:
        raise BenchmarkError(f"unexpected benchmark tier in {run_name}")
    if (
        abs(int(scenario_data.get("windowWidth", 0)) - width) > 1
        or abs(int(scenario_data.get("windowHeight", 0)) - height) > 1
    ):
        raise BenchmarkError(
            f"window did not reach requested size in {run_name}: "
            f"{scenario_data.get('windowWidth')}x{scenario_data.get('windowHeight')}"
        )
    if content == "video" and not (
        scenario_data.get("videoHasVideo")
        and scenario_data.get("videoHasFrame")
        and scenario_data.get("videoReadyAtWarmup")
    ):
        raise BenchmarkError(f"video surface was not ready before warmup in {run_name}")
    raw["runContext"] = {
        "name": run_name,
        "repeat": repeat + 1,
        "environment": session.id,
        "command": command,
        "capturedAt": time.strftime("%Y-%m-%dT%H:%M:%S%z"),
    }
    return raw


def nested_get(data: dict[str, Any], *path: str) -> Any:
    current: Any = data
    for key in path:
        if not isinstance(current, dict):
            return None
        current = current.get(key)
    return current


def number_or_none(value: Any) -> float | None:
    if isinstance(value, (int, float)) and not isinstance(value, bool):
        return float(value)
    return None


def median_of(values: Iterable[float | None]) -> float | None:
    present = [value for value in values if value is not None]
    return statistics.median(present) if present else None


def max_of(values: Iterable[float | None]) -> float | None:
    present = [value for value in values if value is not None]
    return max(present) if present else None


def rounded(value: float | None) -> str:
    return "" if value is None else f"{value:.6f}"


def write_raw_csv(path: Path, results: list[dict[str, Any]]) -> None:
    fieldnames = [
        "run",
        "environment",
        "content",
        "mode",
        "tier",
        "fps",
        "interval_p50_ms",
        "interval_p95_ms",
        "interval_p99_ms",
        "dropped_frames",
        "missed_frames",
        "cpu_percent",
        "gpu_busy_mean",
        "gpu_busy_max",
        "sync_render_p50_ms",
        "sync_render_p99_ms",
        "swap_p50_ms",
        "swap_p99_ms",
        "layout_items",
        "layout_peak_active",
        "rendered_active_mean",
        "rendered_active_max",
        "video_has_frame",
    ]
    with path.open("w", encoding="utf-8", newline="") as handle:
        writer = csv.DictWriter(
            handle, fieldnames=fieldnames, lineterminator="\n"
        )
        writer.writeheader()
        for result in results:
            scenario = result["scenario"]
            metrics = result["metrics"]
            writer.writerow(
                {
                    "run": result["runContext"]["name"],
                    "environment": result["runContext"]["environment"],
                    "content": scenario["content"],
                    "mode": scenario["mode"],
                    "tier": scenario["tier"],
                    "fps": rounded(number_or_none(metrics.get("fps"))),
                    "interval_p50_ms": rounded(
                        number_or_none(nested_get(metrics, "intervalsMs", "p50"))
                    ),
                    "interval_p95_ms": rounded(
                        number_or_none(nested_get(metrics, "intervalsMs", "p95"))
                    ),
                    "interval_p99_ms": rounded(
                        number_or_none(nested_get(metrics, "intervalsMs", "p99"))
                    ),
                    "dropped_frames": metrics.get("droppedFrames", ""),
                    "missed_frames": metrics.get("missedFrames", ""),
                    "cpu_percent": rounded(number_or_none(metrics.get("cpuPercent"))),
                    "gpu_busy_mean": rounded(
                        number_or_none(nested_get(metrics, "gpuBusyPercent", "mean"))
                    ),
                    "gpu_busy_max": rounded(
                        number_or_none(nested_get(metrics, "gpuBusyPercent", "max"))
                    ),
                    "sync_render_p50_ms": rounded(
                        number_or_none(nested_get(metrics, "syncRenderMs", "p50"))
                    ),
                    "sync_render_p99_ms": rounded(
                        number_or_none(nested_get(metrics, "syncRenderMs", "p99"))
                    ),
                    "swap_p50_ms": rounded(
                        number_or_none(nested_get(metrics, "swapMs", "p50"))
                    ),
                    "swap_p99_ms": rounded(
                        number_or_none(nested_get(metrics, "swapMs", "p99"))
                    ),
                    "layout_items": scenario.get("layoutItemCount", ""),
                    "layout_peak_active": scenario.get("layoutMaxActive", ""),
                    "rendered_active_mean": rounded(
                        number_or_none(scenario.get("renderedActiveMean"))
                    ),
                    "rendered_active_max": scenario.get("renderedActiveMax", ""),
                    "video_has_frame": scenario.get("videoHasFrame", False),
                }
            )


def write_summary_csv(path: Path, results: list[dict[str, Any]]) -> None:
    fieldnames = [
        "environment",
        "content",
        "mode",
        "tier",
        "repeats",
        "layout_items",
        "layout_peak_active",
        "rendered_active_mean",
        "rendered_active_max",
        "fps_median",
        "fps_min",
        "interval_p50_median_ms",
        "interval_p95_median_ms",
        "interval_p99_median_ms",
        "interval_p99_max_ms",
        "dropped_median",
        "dropped_max",
        "missed_median",
        "missed_max",
        "cpu_percent_median",
        "gpu_busy_mean_median",
        "gpu_busy_max_max",
        "sync_render_p50_median_ms",
        "sync_render_p99_max_ms",
        "swap_p50_median_ms",
        "swap_p99_max_ms",
    ]
    groups: dict[tuple[str, str, str, int], list[dict[str, Any]]] = {}
    for result in results:
        scenario = result["scenario"]
        key = (
            result["runContext"]["environment"],
            scenario["content"],
            scenario["mode"],
            int(scenario["tier"]),
        )
        groups.setdefault(key, []).append(result)
    with path.open("w", encoding="utf-8", newline="") as handle:
        writer = csv.DictWriter(
            handle, fieldnames=fieldnames, lineterminator="\n"
        )
        writer.writeheader()
        for key in sorted(groups):
            environment, content, mode, tier = key
            runs = groups[key]
            scenarios = [run["scenario"] for run in runs]
            metrics = [run["metrics"] for run in runs]
            fps = [number_or_none(item.get("fps")) for item in metrics]
            p50 = [
                number_or_none(nested_get(item, "intervalsMs", "p50"))
                for item in metrics
            ]
            p95 = [
                number_or_none(nested_get(item, "intervalsMs", "p95"))
                for item in metrics
            ]
            p99 = [
                number_or_none(nested_get(item, "intervalsMs", "p99"))
                for item in metrics
            ]
            dropped = [
                number_or_none(item.get("droppedFrames")) for item in metrics
            ]
            missed = [number_or_none(item.get("missedFrames")) for item in metrics]
            cpu = [number_or_none(item.get("cpuPercent")) for item in metrics]
            gpu_mean = [
                number_or_none(nested_get(item, "gpuBusyPercent", "mean"))
                for item in metrics
            ]
            gpu_max = [
                number_or_none(nested_get(item, "gpuBusyPercent", "max"))
                for item in metrics
            ]
            sync_p50 = [
                number_or_none(nested_get(item, "syncRenderMs", "p50"))
                for item in metrics
            ]
            sync_p99 = [
                number_or_none(nested_get(item, "syncRenderMs", "p99"))
                for item in metrics
            ]
            swap_p50 = [
                number_or_none(nested_get(item, "swapMs", "p50"))
                for item in metrics
            ]
            swap_p99 = [
                number_or_none(nested_get(item, "swapMs", "p99"))
                for item in metrics
            ]
            writer.writerow(
                {
                    "environment": environment,
                    "content": content,
                    "mode": mode,
                    "tier": tier,
                    "repeats": len(runs),
                    "layout_items": scenarios[0].get("layoutItemCount", ""),
                    "layout_peak_active": scenarios[0].get("layoutMaxActive", ""),
                    "rendered_active_mean": rounded(
                        median_of(
                            number_or_none(item.get("renderedActiveMean"))
                            for item in scenarios
                        )
                    ),
                    "rendered_active_max": max(
                        (int(item.get("renderedActiveMax", 0)) for item in scenarios),
                        default=0,
                    ),
                    "fps_median": rounded(median_of(fps)),
                    "fps_min": rounded(min((value for value in fps if value is not None),
                                           default=None)),
                    "interval_p50_median_ms": rounded(median_of(p50)),
                    "interval_p95_median_ms": rounded(median_of(p95)),
                    "interval_p99_median_ms": rounded(median_of(p99)),
                    "interval_p99_max_ms": rounded(max_of(p99)),
                    "dropped_median": rounded(median_of(dropped)),
                    "dropped_max": rounded(max_of(dropped)),
                    "missed_median": rounded(median_of(missed)),
                    "missed_max": rounded(max_of(missed)),
                    "cpu_percent_median": rounded(median_of(cpu)),
                    "gpu_busy_mean_median": rounded(median_of(gpu_mean)),
                    "gpu_busy_max_max": rounded(max_of(gpu_max)),
                    "sync_render_p50_median_ms": rounded(median_of(sync_p50)),
                    "sync_render_p99_max_ms": rounded(max_of(sync_p99)),
                    "swap_p50_median_ms": rounded(median_of(swap_p50)),
                    "swap_p99_max_ms": rounded(max_of(swap_p99)),
                }
            )


def print_summary(results: list[dict[str, Any]]) -> None:
    groups: dict[tuple[str, str, str, int], list[dict[str, Any]]] = {}
    for result in results:
        scenario = result["scenario"]
        key = (
            result["runContext"]["environment"],
            scenario["content"],
            scenario["mode"],
            int(scenario["tier"]),
        )
        groups.setdefault(key, []).append(result)
    print(
        f"{'environment':<26} {'content':<7} {'mode':<7} {'tier':>5} "
        f"{'fps':>7} {'P50':>7} {'P95':>7} {'P99':>7} "
        f"{'drop':>5} {'miss':>5} {'CPU%':>7} {'GPU%':>7}"
    )
    for key in sorted(groups):
        environment, content, mode, tier = key
        runs = groups[key]
        metrics = [run["metrics"] for run in runs]
        values = lambda getter: [value for value in (getter(item) for item in metrics)
                                 if value is not None]
        median = lambda getter: statistics.median(values(getter)) if values(getter) else 0.0
        print(
            f"{environment:<26} {content:<7} {mode:<7} {tier:>5} "
            f"{median(lambda m: number_or_none(m.get('fps'))):>7.2f} "
            f"{median(lambda m: number_or_none(nested_get(m, 'intervalsMs', 'p50'))):>7.2f} "
            f"{median(lambda m: number_or_none(nested_get(m, 'intervalsMs', 'p95'))):>7.2f} "
            f"{median(lambda m: number_or_none(nested_get(m, 'intervalsMs', 'p99'))):>7.2f} "
            f"{median(lambda m: number_or_none(m.get('droppedFrames'))):>5.0f} "
            f"{median(lambda m: number_or_none(m.get('missedFrames'))):>5.0f} "
            f"{median(lambda m: number_or_none(m.get('cpuPercent'))):>7.1f} "
            f"{median(lambda m: number_or_none(nested_get(m, 'gpuBusyPercent', 'mean'))):>7.1f}"
        )


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", default="target/debug/mocchi")
    parser.add_argument(
        "--output-dir", default="benchmarks/danmaku/results/latest"
    )
    parser.add_argument("--preset", choices=["quick", "full"], default="full")
    parser.add_argument(
        "--scenario",
        action="append",
        help="override preset with mode,content,tier; repeatable",
    )
    parser.add_argument(
        "--session", choices=["host", "nested4k", "both"], default="both"
    )
    parser.add_argument("--repeat", type=int, default=2)
    parser.add_argument("--seconds", type=float, default=4.0)
    parser.add_argument("--warmup-ms", type=int, default=2000)
    parser.add_argument("--font-size", type=int, default=16)
    parser.add_argument("--host-width", type=int, default=1920)
    parser.add_argument("--host-height", type=int, default=1080)
    parser.add_argument("--host-hz", type=int, default=60)
    parser.add_argument("--nested-width", type=int, default=3840)
    parser.add_argument("--nested-height", type=int, default=2160)
    parser.add_argument("--nested-hz", type=int, default=120)
    parser.add_argument("--video", default=str(DEFAULT_VIDEO))
    parser.add_argument("--overwrite", action="store_true")
    args = parser.parse_args()

    os.chdir(ROOT)
    binary = Path(args.binary)
    if not binary.is_absolute():
        binary = ROOT / binary
    if not binary.is_file():
        raise BenchmarkError(f"benchmark binary not found: {binary}")
    if args.repeat < 1:
        raise BenchmarkError("--repeat must be at least 1")
    if args.seconds <= 0 or args.warmup_ms < 100:
        raise BenchmarkError("invalid measurement duration or warmup")
    args.output_dir = Path(args.output_dir)
    if not args.output_dir.is_absolute():
        args.output_dir = ROOT / args.output_dir
    if args.output_dir.exists() and any(args.output_dir.iterdir()):
        if not args.overwrite:
            raise BenchmarkError(
                f"output directory is not empty: {args.output_dir} "
                "(pass --overwrite to replace it)"
            )
        shutil.rmtree(args.output_dir)
    (args.output_dir / "raw").mkdir(parents=True, exist_ok=True)
    (args.output_dir / "logs").mkdir(parents=True, exist_ok=True)

    scenarios = parse_scenarios(args.scenario, args.preset)
    video_path = Path(args.video)
    video_metadata = ensure_video(video_path)
    sessions_requested = (
        ["host", "nested4k"] if args.session == "both" else [args.session]
    )
    environment_report: dict[str, Any] = {
        "machine": machine_metadata(),
        "binary": str(binary),
        "profile": "release" if "release" in binary.parts else "debug",
        "video": video_metadata,
        "measurement": {
            "seconds": args.seconds,
            "warmupMs": args.warmup_ms,
            "fontSize": args.font_size,
            "repeat": args.repeat,
            "scenarios": [
                {"mode": mode, "content": content, "tier": tier}
                for mode, content, tier in scenarios
            ],
        },
        "sessions": [],
    }

    results: list[dict[str, Any]] = []
    session_factories: dict[str, Any] = {
        "host": lambda: HostSession(
            args.host_width, args.host_height, args.host_hz
        ),
        "nested4k": lambda: NestedKWinSession(
            args.nested_width, args.nested_height, args.nested_hz
        ),
    }
    for session_name in sessions_requested:
        with session_factories[session_name]() as session:
            environment_report["sessions"].append(session.metadata)
            (args.output_dir / "environment.json").write_text(
                json.dumps(environment_report, indent=2, ensure_ascii=False) + "\n",
                encoding="utf-8",
            )
            for repeat in range(args.repeat):
                ordered = scenarios if repeat % 2 == 0 else list(reversed(scenarios))
                for scenario in ordered:
                    mode, content, tier = scenario
                    print(
                        f"[{session.id}] repeat {repeat + 1}/{args.repeat} "
                        f"mode={mode} content={content} tier={tier}",
                        flush=True,
                    )
                    raw = run_benchmark(
                        binary,
                        session,
                        scenario,
                        repeat,
                        args,
                        video_path,
                    )
                    run_name = raw["runContext"]["name"]
                    (args.output_dir / "raw" / f"{run_name}.json").write_text(
                        json.dumps(raw, indent=2, ensure_ascii=False) + "\n",
                        encoding="utf-8",
                    )
                    results.append(raw)

    write_raw_csv(args.output_dir / "raw_results.csv", results)
    write_summary_csv(args.output_dir / "summary.csv", results)
    (args.output_dir / "environment.json").write_text(
        json.dumps(environment_report, indent=2, ensure_ascii=False) + "\n",
        encoding="utf-8",
    )
    print()
    print_summary(results)
    print(f"\nResults written to {args.output_dir}")
    return 0


if __name__ == "__main__":
    try:
        raise SystemExit(main())
    except BenchmarkError as error:
        print(f"error: {error}", file=sys.stderr)
        raise SystemExit(1)
