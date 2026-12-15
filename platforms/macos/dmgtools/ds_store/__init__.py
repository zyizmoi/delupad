from importlib.metadata import version

from .store import DSStore, DSStoreEntry

try:
    __version__ = version("ds_store")
except Exception:  # vendored copy (see ../README.md): pinned release 1.3.4
    __version__ = "1.3.4"

__all__ = ["DSStore", "DSStoreEntry", "__version__"]
