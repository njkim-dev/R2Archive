import json
import os
import signal
import subprocess
import sys

from log_privacy import redact_ips


def private_line(line):
    try:
        data = json.loads(line)
    except ValueError:
        return "proxy process diagnostic\n"
    if not isinstance(data, dict):
        return "proxy process diagnostic\n"
    request = data.get("request")
    safe = {k: data[k] for k in ("level", "ts", "logger", "status", "duration", "err_id") if k in data}
    if isinstance(request, dict):
        method = request.get("method")
        safe["request"] = {"method": method if method in {"HEAD", "GET", "POST", "PUT", "PATCH", "DELETE", "OPTIONS"} else "OTHER"}
    message = str(data.get("msg", ""))
    if "dial tcp" in message:
        safe["msg"] = "dial tcp [IP] failed"
    elif "timeout" in message.lower():
        safe["msg"] = "proxy timeout"
    elif "connection reset" in message.lower():
        safe["msg"] = "connection reset"
    elif "broken pipe" in message.lower():
        safe["msg"] = "broken pipe"
    elif request is None and "http" not in message and "/" not in message and "?" not in message:
        safe["msg"] = message
    else:
        safe["msg"] = "proxy request diagnostic"
    return redact_ips(json.dumps(safe)) + "\n"


def main(command):
    process = subprocess.Popen(command, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, encoding='utf-8', errors='replace', bufsize=1, start_new_session=True)

    def forward(number, _frame):
        if process.poll() is None:
            try:
                os.killpg(process.pid, number)
            except ProcessLookupError:
                pass

    for number in (signal.SIGTERM, signal.SIGINT, signal.SIGHUP):
        signal.signal(number, forward)
    try:
        for line in process.stdout:
            sys.stdout.write(private_line(line))
            sys.stdout.flush()
        status = process.wait()
        return status if status >= 0 else 128 - status
    finally:
        if process.poll() is None:
            process.terminate()
            try:
                process.wait(timeout=15)
            except subprocess.TimeoutExpired:
                process.kill()
                process.wait()


if __name__ == '__main__':
    if len(sys.argv) < 2:
        raise SystemExit('A server command is required')
    raise SystemExit(main(sys.argv[1:]))
