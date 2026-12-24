import os

if os.getenv("R2_NATIVE") == "0":
    core = None
else:
    try:
        import r2_texture_native as core
        if not hasattr(core, "catalog_rows"):
            raise ImportError("r2-texture-native 0.3 is required")
    except ImportError:
        if os.getenv("R2_NATIVE") == "1":
            raise
        core = None
