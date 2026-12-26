import argparse

p = argparse.ArgumentParser(prog="resize", description="Makes pictures smaller")
p.add_argument("-w", "--width", metavar="PIXELS", type=int, default=800, help="the new width")
p.add_argument("-o", "--out", metavar="DIR", default=".", help="where to write them")
p.add_argument("-v", "--verbose", action="store_true", help="say what is done")
p.add_argument("file", metavar="FILE", help="the picture")
p.add_argument("more", metavar="MORE", nargs="*", help="more pictures")
a = p.parse_args()
print(a.width, a.out, str(a.verbose).lower(), a.file, ",".join(a.more))
