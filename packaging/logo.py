"""Puts our icon in place of Chromium's logo, which notifications show. CEF has no setting for it.

Usage: logo.py resources.pak icon-64.png icon-128.png icon-256.png
"""
import struct
import sys

path, *icons = sys.argv[1:]
icons = [open(icon, "rb").read() for icon in icons]
pack = open(path, "rb").read()
assert pack[0] == 5, "resources.pak has a new format"
# The last entry only says where the data ends.
count = struct.unpack_from("<H", pack, 8)[0] + 1
entries = [struct.unpack_from("<HI", pack, 12 + index * 6) for index in range(count)]
data = [pack[start:end] for (_, start), (_, end) in zip(entries, entries[1:])]


def size(image):
    return image[16:24] if image.startswith(b"\x89PNG") else None


# The numbers of resources change with each version, but the logo is always square images of these sizes in a row.
sizes = [size(icon) for icon in icons]
found = [index for index in range(len(data)) if [size(image) for image in data[index:index + 3]] == sizes]
if len(found) != 1:
    print(f"Warning: found Chromium's logo {len(found)} times, so notifications keep it", file=sys.stderr)
    sys.exit()
data[found[0]:found[0] + 3] = icons

start = entries[0][1]
table = b""
for (number, _), content in zip(entries, [*data, b""]):
    table += struct.pack("<HI", number, start)
    start += len(content)
with open(path, "wb") as file:
    file.write(pack[:12] + table + pack[12 + len(table):entries[0][1]] + b"".join(data))
