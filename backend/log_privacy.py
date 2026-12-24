import logging
from copy import copy
import re

from uvicorn.logging import AccessFormatter, DefaultFormatter

_V4 = r"(?:[0-9]{1,3}\.){3}[0-9]{1,3}"
_ZONE = r"(?:%[0-9A-Za-z_.-]+)?"
_V6_MAPPED = rf"(?=[0-9A-Fa-f:]*::|(?:[0-9A-Fa-f]{{1,4}}:){{5}})(?:[0-9A-Fa-f]{{0,4}}:){{1,7}}{_V4}{_ZONE}"
_V6 = rf"(?=[0-9A-Fa-f:]*::|(?:[0-9A-Fa-f]{{1,4}}:){{7}})(?:[0-9A-Fa-f]{{0,4}}:){{1,7}}[0-9A-Fa-f]{{0,4}}{_ZONE}"
IP_PATTERN = rf"(?<![0-9A-Za-z_:.])(?:{_V6_MAPPED}|{_V6})(?![0-9A-Za-z_:.])|(?<![0-9A-Za-z_.]){_V4}(?![0-9A-Za-z_.])"
IP_REGEX = re.compile(IP_PATTERN)


def redact_ips(text):
    return IP_REGEX.sub('[IP]', text)


class PrivacyFormatter(DefaultFormatter):
    def formatException(self, exc_info):
        return exc_info[0].__name__


    def format(self, record: logging.LogRecord) -> str:
        if record.name.startswith(("httpx", "httpcore", "slowapi", "multipart", "python_multipart")):
            return f"{record.levelname} internal transport event"
        record = copy(record)
        record.exc_text = None
        if record.name == "uvicorn.error" and ("HTTP request" in str(record.msg) or "response" in str(record.msg)):
            record.msg, record.args = "HTTP protocol error", ()
        return redact_ips(super().format(record))


class PrivacyAccessFormatter(AccessFormatter):
    def format(self, record: logging.LogRecord) -> str:
        if not isinstance(record.args, tuple) or len(record.args) != 5:
            return "HTTP request"
        _, method, _, version, status = record.args
        record = copy(record)
        record.args = ("", method if method in {"GET", "HEAD", "POST", "PUT", "DELETE", "PATCH", "OPTIONS"} else "OTHER",
                       "/[private]", version, status)
        return redact_ips(super().format(record))
