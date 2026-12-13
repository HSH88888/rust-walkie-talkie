#!/usr/bin/env python3
"""Put classes.dex and lib/arm64-v8a/*.so into the APK aapt2 produced.

    pack_apk.py <base.apk> <classes.dex> <libwalkie.so> <out.apk>
"""
import sys
import zipfile

STAMP = (2026, 12, 13, 0, 0, 0)


def main():
    if len(sys.argv) != 5:
        print("usage: pack_apk.py <base.apk> <classes.dex> <lib.so> <out.apk>")
        return 2
    base, dex, so, out = sys.argv[1:]

    src = zipfile.ZipFile(base)
    dst = zipfile.ZipFile(out, "w", zipfile.ZIP_DEFLATED)
    for info in src.infolist():
        data = src.read(info.filename)
        zi = zipfile.ZipInfo(info.filename, date_time=STAMP)
        zi.compress_type = (
            zipfile.ZIP_STORED if info.filename == "resources.arsc" else zipfile.ZIP_DEFLATED
        )
        dst.writestr(zi, data)
    src.close()

    zi = zipfile.ZipInfo("classes.dex", date_time=STAMP)
    zi.compress_type = zipfile.ZIP_DEFLATED
    with open(dex, "rb") as f:
        dst.writestr(zi, f.read())

    zi = zipfile.ZipInfo("lib/arm64-v8a/libwalkie.so", date_time=STAMP)
    zi.compress_type = zipfile.ZIP_DEFLATED
    with open(so, "rb") as f:
        dst.writestr(zi, f.read())

    dst.close()
    print("packed", out)
    return 0


if __name__ == "__main__":
    sys.exit(main())
