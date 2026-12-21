"""SHA-256 of a file, with a fallback for CPython before 3.11."""
import hashlib


def sha256_file(path):
    """Hex SHA-256 of `path`.

    ``hashlib.file_digest`` only exists from Python 3.11; the build tools are
    also exercised on 3.10, so the streaming fallback keeps them usable there.
    """
    digest = getattr(hashlib, "file_digest", None)
    if digest is not None:
        with open(path, "rb") as stream:
            return digest(stream, "sha256").hexdigest()
    hasher = hashlib.sha256()
    with open(path, "rb") as stream:
        for block in iter(lambda: stream.read(1 << 20), b""):
            hasher.update(block)
    return hasher.hexdigest()
