#!/usr/bin/env python3
"""
gui_bridge.py - JSON-lines bridge between the desktop app (gui/) and the engine.

Reads one JSON request from stdin and writes one JSON event per line to stdout.
Everything the engine prints or logs is kept off stdout.

Requests:
    {"cmd": "clean", "level": "moderate",
     "jobs": [{"id": 1, "input": "...", "partial": "...", "output": "..."}]}
    {"cmd": "tags", "path": "..."}
"""

import json
import logging
import os
import re
import sys

_events = os.fdopen(os.dup(sys.stdout.fileno()), "w", encoding="utf-8", newline="\n")
# The engine prints and logs to stdout; send all of that to stderr instead.
sys.stdout = sys.stderr


def emit(event, **fields):
    _events.write(json.dumps({"event": event, **fields}) + "\n")
    _events.flush()


class LogForwarder(logging.Handler):
    """Turns the engine's log records into stage and note events."""

    def __init__(self):
        super().__init__(logging.INFO)
        self.job = None

    def emit(self, record):
        if self.job is None:
            return
        text = record.getMessage()
        stage = re.match(r"Stage (\d):", text)
        if stage:
            emit("stage", id=self.job, stage=int(stage.group(1)))
        elif record.levelno >= logging.WARNING:
            emit("note", id=self.job, text=text)


def clean(engine, request):
    forwarder = LogForwarder()
    logging.getLogger().addHandler(forwarder)
    level = request["level"]

    for job in request["jobs"]:
        forwarder.job = job["id"]
        partial, output = job["partial"], job["output"]
        emit("start", id=job["id"])
        try:
            os.makedirs(os.path.dirname(output), exist_ok=True)
            # Write to a side file and rename it, so that a crash or a cancel
            # never leaves something that looks like a finished result.
            _, stats = engine.process_audio(
                job["input"], partial, level in ("aggressive", "extreme"), level
            )
            os.replace(partial, output)
            emit(
                "done",
                id=job["id"],
                output=output,
                watermarks=int(stats.watermarks_detected),
                patterns=int(stats.patterns_normalized),
                seconds=float(stats.processing_time),
                tags={k: [str(i) for i in v] for k, v in stats.metadata_removed.items() if v},
            )
        except Exception as error:
            # On failure the engine copies the untouched input to its output path.
            if os.path.exists(partial):
                os.remove(partial)
            emit("failed", id=job["id"], error=str(error) or type(error).__name__)
        forwarder.job = None


def main():
    request = json.loads(sys.stdin.buffer.read().decode("utf-8"))
    import ai_audio_fingerprint_remover as engine

    if request["cmd"] == "tags":
        emit("tags", tags=engine.display_metadata(request["path"]))
    else:
        emit("ready")
        clean(engine, request)
    emit("finished")


if __name__ == "__main__":
    main()
