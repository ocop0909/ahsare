import os.path as osp
from os.path import join, splitext
for p in ["/a/b/", "a", "", "/", "a//b", "x.tar.gz", ".bashrc", "a/.b.c", "/a/../b"]:
    print(osp.basename(p), osp.dirname(p), *splitext(p), osp.normpath(p) if p else "", osp.isabs(p), sep="|")
print(join("a", "/b"), join("a/", "b"), join("a", ""), osp.relpath("a/b", "a/c"), osp.commonprefix(["abc", "abd"]))
