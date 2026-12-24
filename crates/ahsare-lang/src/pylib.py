# The library of a program written as Python is written (docs/DESIGN_V64.md). `pylib.rs`
# reads this text only for a program that imports one of its modules, and keeps only what
# the program uses. `__pl_os_path_join` is `os.path.join`; `__plc_os_sep` is the value
# `os.sep`. A path is a text, a date is a text (`2026-03-01 10:30:00`). The program around
# it may be read by Ahsare's rules or by Python's: nothing here rests on the difference
# (no `/`, no `%` of a negative number, no `a or b` as a value).
#: os
def __pl_os_path_join(first, *rest):
    out = str(first)
    for piece in rest:
        p = str(piece)
        if __py_lib("isabs", [p]):
            out = p
        elif out == "" or out.endswith("/"):
            out = out + p
        else:
            out = out + "/" + p
    return out

def __pl_os_path_split(p):
    i = p.rfind("/") + 1
    head = p[:i]
    tail = p[i:]
    if head != "" and head != "/" * len(head):
        head = head.rstrip("/")
    return tuple([head, tail])

def __pl_os_path_basename(p):
    return p[p.rfind("/") + 1:]

def __pl_os_path_dirname(p):
    return __pl_os_path_split(p)[0]

def __pl_os_path_splitext(p):
    base = p.rfind("/") + 1
    dot = p.rfind(".")
    if dot <= base:
        return tuple([p, ""])
    i = base
    while i < dot:
        if p[i] != ".":
            return tuple([p[:dot], p[dot:]])
        i += 1
    return tuple([p, ""])

def __pl_os_path_exists(p):
    return __py_sys("exists", [p])

def __pl_os_path_isfile(p):
    return __py_sys("isfile", [p])

def __pl_os_path_isdir(p):
    return __py_sys("isdir", [p])

def __pl_os_path_islink(p):
    return __py_sys("islink", [p])

def __pl_os_path_lexists(p):
    return __py_sys("exists", [p]) or __py_sys("islink", [p])

def __pl_os_path_samefile(a, b):
    return __pl_os_path_realpath(a) == __pl_os_path_realpath(b)

def __pl_os_path_isabs(p):
    return __py_lib("isabs", [p])

def __pl_os_path_getsize(p):
    return __py_sys("stat", [p])[0]

def __pl_os_path_getmtime(p):
    return __py_sys("stat", [p])[1]

def __pl_os_path_abspath(p):
    return __py_sys("abspath", [p])

def __pl_os_path_realpath(p):
    return __py_sys("realpath", [p])

def __pl_os_path_normpath(p):
    if p == "":
        return "."
    root = "/" if p.startswith("/") else ""
    out = []
    for part in p.split("/"):
        if part == "" or part == ".":
            continue
        if part == ".." and len(out) > 0 and out[-1] != "..":
            out.pop()
        elif part != ".." or root == "":
            out.append(part)
    done = root + "/".join(out)
    if done == "":
        return "."
    return done

def __pl_os_path_expanduser(p):
    if p == "~" or p.startswith("~/"):
        return __py_sys("home", []) + p[1:]
    return p

def __pl_os_path_relpath(p, start="."):
    a = [x for x in __py_sys("abspath", [start]).split("/") if x != ""]
    b = [x for x in __py_sys("abspath", [p]).split("/") if x != ""]
    n = 0
    while n < len(a) and n < len(b) and a[n] == b[n]:
        n += 1
    out = [".." for _ in a[n:]] + b[n:]
    if len(out) == 0:
        return "."
    return "/".join(out)

def __pl_os_path_commonprefix(paths):
    if len(paths) == 0:
        return ""
    low = min(paths)
    high = max(paths)
    n = 0
    while n < len(low) and n < len(high) and low[n] == high[n]:
        n += 1
    return low[:n]

def __pl_os_listdir(path="."):
    return __py_sys("listdir", [path])

def __pl_os_walk(top, topdown=True):
    out = []
    todo = [str(top)]
    while len(todo) > 0:
        here = todo.pop()
        if not __py_sys("isdir", [here]):
            continue
        two = __py_sys("split_dir", [here])
        dirs = sorted(two[0])
        out.append(tuple([here, dirs, sorted(two[1])]))
        i = len(dirs) - 1
        while i >= 0:
            next_one = __pl_os_path_join(here, dirs[i])
            if not __py_sys("islink", [next_one]):
                todo.append(next_one)
            i -= 1
    if not topdown:
        out.reverse()
    return out

def __pl_os_getcwd():
    return __py_sys("getcwd", [])

def __pl_os_chdir(path):
    __py_sys("chdir", [path])

def __pl_os_mkdir(path, mode=511):
    __py_sys("mkdir", [path])

def __pl_os_makedirs(name, mode=511, exist_ok=False):
    __py_sys("makedirs", [name, exist_ok])

def __pl_os_remove(path):
    __py_sys("remove", [path])

def __pl_os_unlink(path):
    __py_sys("remove", [path])

def __pl_os_rmdir(path):
    __py_sys("rmdir", [path])

def __pl_os_rename(src, dst):
    __py_sys("rename", [src, dst])

def __pl_os_replace(src, dst):
    __py_sys("rename", [src, dst])

def __pl_os_chmod(path, mode):
    __py_sys("chmod", [path, mode])

class __pl_os_stat_result:
    def __init__(self, parts):
        self.st_size = parts[0]
        self.st_mtime = parts[1]
        self.st_mode = parts[2]

def __pl_os_stat(path):
    return __pl_os_stat_result(__py_sys("stat", [path]))

def __pl_os_lstat(path):
    return __pl_os_stat_result(__py_sys("lstat", [path]))

def __pl_os_readlink(path):
    return __py_sys("readlink", [path])

class __pl_os_DirEntry:
    def __init__(self, folder, name):
        self.name = name
        self.path = __pl_os_path_join(folder, name)
    def is_file(self, follow_symlinks=True):
        if not follow_symlinks and __py_sys("islink", [self.path]):
            return False
        return __py_sys("isfile", [self.path])
    def is_dir(self, follow_symlinks=True):
        if not follow_symlinks and __py_sys("islink", [self.path]):
            return False
        return __py_sys("isdir", [self.path])
    def is_symlink(self):
        return __py_sys("islink", [self.path])
    def stat(self, follow_symlinks=True):
        if follow_symlinks:
            return __pl_os_stat(self.path)
        return __pl_os_lstat(self.path)

class __pl_osscan:
    def __init__(self, entries):
        self.entries = entries
    def __iter__(self):
        return iter(self.entries)
    def __enter__(self):
        return self.entries
    def __exit__(self, kind, value, trace):
        return False
    def close(self):
        pass

def __pl_os_scandir(path="."):
    return __pl_osscan([__pl_os_DirEntry(path, n) for n in __py_sys("listdir", [path])])

def __pl_os_getenv(key, default=None):
    env = __py_sys("environ", [])
    if key in env:
        return env[key]
    return default

def __pl_os_system(command):
    r = __py_sys("run", [command, True])
    __py_out(r[1])
    __py_err(r[2])
    return r[0]

def __pl_os_cpu_count():
    return __py_lib("cpus", [])

def __plc_os_environ():
    return __py_sys("environ", [])

def __plc_os_sep():
    return "/"

def __plc_os_linesep():
    return "\n"

def __plc_os_devnull():
    return "/dev/null"

#: glob os
def __pl_glob_match(base, parts, k, hidden, out):
    if k == len(parts):
        if __py_sys("exists", [base]):
            out.append(base)
        return None
    part = parts[k]
    join = base
    if base != "" and not base.endswith("/"):
        join = base + "/"
    here = base
    if base == "":
        here = "."
    if part == "**":
        if k + 1 == len(parts):
            out.append(join)
        else:
            __pl_glob_match(base, parts, k + 1, hidden, out)
        if not __py_sys("isdir", [here]):
            return None
        two = __py_sys("split_dir", [here])
        for d in sorted(two[0]):
            if hidden or not d.startswith("."):
                if k + 1 == len(parts):
                    __pl_glob_all(join + d, hidden, out)
                else:
                    __pl_glob_match(join + d, parts, k, hidden, out)
        if k + 1 == len(parts):
            for f in sorted(two[1]):
                if hidden or not f.startswith("."):
                    out.append(join + f)
        return None
    if not ("*" in part or "?" in part or "[" in part):
        __pl_glob_match(join + part, parts, k + 1, hidden, out)
        return None
    if not __py_sys("isdir", [here]):
        return None
    for name in sorted(__py_sys("listdir", [here])):
        if name.startswith(".") and not hidden and not part.startswith("."):
            continue
        if __py_lib("fnmatch", [name, part]):
            if k + 1 == len(parts):
                out.append(join + name)
            elif __py_sys("isdir", [join + name]):
                __pl_glob_match(join + name, parts, k + 1, hidden, out)
    return None

def __pl_glob_all(base, hidden, out):
    out.append(base)
    two = __py_sys("split_dir", [base])
    for d in sorted(two[0]):
        if hidden or not d.startswith("."):
            __pl_glob_all(base + "/" + d, hidden, out)
    for f in sorted(two[1]):
        if hidden or not f.startswith("."):
            out.append(base + "/" + f)
    return None

def __pl_glob_glob(pathname, root_dir=None, recursive=False, include_hidden=False):
    p = str(pathname)
    base = ""
    if p.startswith("/"):
        base = "/"
    parts = [x for x in p.split("/") if x != ""]
    if not recursive:
        parts = ["*" if x == "**" else x for x in parts]
    if root_dir is not None:
        root = str(root_dir).rstrip("/") + "/"
        found = []
        __pl_glob_match(root, parts, 0, include_hidden, found)
        return [f[len(root):] for f in found if f != root]
    out = []
    __pl_glob_match(base, parts, 0, include_hidden, out)
    return [f for f in out if f != ""]

def __pl_glob_iglob(pathname, root_dir=None, recursive=False, include_hidden=False):
    return __pl_glob_glob(pathname, root_dir, recursive, include_hidden)

def __pl_fnmatch_fnmatch(name, pat):
    return __py_lib("fnmatch", [name, pat])

def __pl_fnmatch_fnmatchcase(name, pat):
    return __py_lib("fnmatch", [name, pat])

def __pl_fnmatch_filter(names, pat):
    return [n for n in names if __py_lib("fnmatch", [n, pat])]

#: pathlib os glob
def __pl_pathlib_clean(p):
    root = "/" if p.startswith("/") else ""
    parts = [x for x in p.split("/") if x != "" and x != "."]
    out = root + "/".join(parts)
    if out == "":
        return "."
    return out

def __pl_pathlib_Path(*parts):
    if len(parts) == 0:
        return "."
    return __pl_pathlib_clean(__pl_os_path_join(parts[0], *parts[1:]))

def __pl_pathlib_PurePath(*parts):
    return __pl_pathlib_Path(*parts)

def __pl_pathlib_PosixPath(*parts):
    return __pl_pathlib_Path(*parts)

def __pl_pathlib_PurePosixPath(*parts):
    return __pl_pathlib_Path(*parts)

def __pl_pathlib_Path_cwd():
    return __py_sys("getcwd", [])

def __pl_pathlib_Path_home():
    return __py_sys("home", [])

def __pl_path_slash(a, b):
    if type(a) == "String":
        if a == ".":
            return __pl_pathlib_clean(str(b))
        return __pl_pathlib_clean(__pl_os_path_join(a, b))
    if type(b) == "String":
        return __pl_pathlib_clean(__pl_os_path_join(str(a), b))
    return a / b

def __pl_pathf_name(p):
    if type(p) != "String":
        return p.name
    if p == "." or p == "/":
        return ""
    return p[p.rfind("/") + 1:]

def __pl_path_ext(name):
    dot = name.rfind(".")
    if dot <= 0 or dot == len(name) - 1:
        return ""
    return name[dot:]

def __pl_pathf_suffix(p):
    if type(p) != "String":
        return p.suffix
    return __pl_path_ext(__pl_pathf_name(p))

def __pl_pathf_suffixes(p):
    if type(p) != "String":
        return p.suffixes
    name = __pl_pathf_name(p).lstrip(".")
    return ["." + x for x in name.split(".")[1:]]

def __pl_pathf_stem(p):
    if type(p) != "String":
        return p.stem
    name = __pl_pathf_name(p)
    return name[:len(name) - len(__pl_path_ext(name))]

def __pl_pathf_parent(p):
    if type(p) != "String":
        return p.parent
    i = p.rfind("/")
    if i < 0:
        return "."
    if i == 0:
        return "/"
    return p[:i]

def __pl_pathf_parents(p):
    if type(p) != "String":
        return p.parents
    out = []
    here = p
    while __pl_pathf_parent(here) != here:
        here = __pl_pathf_parent(here)
        out.append(here)
    return out

def __pl_pathf_parts(p):
    if type(p) != "String":
        return p.parts
    out = [x for x in p.split("/") if x != "" and x != "."]
    if p.startswith("/"):
        return ["/"] + out
    return out

def __pl_path_exists(p):
    return __py_sys("exists", [p])

def __pl_path_is_file(p):
    return __py_sys("isfile", [p])

def __pl_path_is_dir(p):
    return __py_sys("isdir", [p])

def __pl_path_is_symlink(p):
    return __py_sys("islink", [p])

def __pl_path_is_absolute(p):
    return __py_lib("isabs", [p])

def __pl_path_read_text(p, encoding=None, errors=None):
    return __py_sys("read", [p, errors]).replace("\r\n", "\n")

def __pl_path_read_bytes(p):
    return __py_sys("read_b", [p])

def __pl_path_write_text(p, data, encoding=None, errors=None, newline=None):
    __py_sys("write", [p, data])
    return len(data)

def __pl_path_write_bytes(p, data):
    __py_sys("write", [p, data])
    return __py_lib("utf8len", [data])

def __pl_path_iterdir(p):
    if p == ".":
        return sorted(__py_sys("listdir", [p]))
    return [__pl_os_path_join(p, n) for n in sorted(__py_sys("listdir", [p]))]

def __pl_path_glob(p, pattern):
    found = __pl_glob_glob(pattern, p, True, True)
    out = []
    for f in found:
        q = __pl_path_slash(p, f)
        if not (q in out[-1:]):
            out.append(q)
    return out

def __pl_path_rglob(p, pattern):
    return __pl_path_glob(p, "**/" + pattern)

def __pl_path_mkdir(p, mode=511, parents=False, exist_ok=False):
    if parents or (exist_ok and __py_sys("isdir", [p])):
        __py_sys("makedirs", [p, exist_ok])
    else:
        __py_sys("mkdir", [p])

def __pl_path_touch(p, mode=438, exist_ok=True):
    if not exist_ok and __py_sys("exists", [p]):
        raise FileExistsError("[Errno 17] File exists: '" + p + "'")
    __py_sys("touch", [p])

def __pl_path_unlink(p, missing_ok=False):
    if missing_ok and not __py_sys("exists", [p]) and not __py_sys("islink", [p]):
        return None
    __py_sys("remove", [p])

def __pl_path_rmdir(p):
    __py_sys("rmdir", [p])

def __pl_path_rename(p, target):
    __py_sys("rename", [p, target])
    return target

def __pl_path_chmod(p, mode):
    __py_sys("chmod", [p, mode])

def __pl_path_stat(p):
    return __pl_os_stat(p)

def __pl_path_resolve(p, strict=False):
    if strict and not __py_sys("exists", [p]):
        raise FileNotFoundError("[Errno 2] No such file or directory: '" + p + "'")
    return __py_sys("realpath", [p])

def __pl_path_absolute(p):
    if __py_lib("isabs", [p]):
        return p
    return __pl_path_slash(__py_sys("getcwd", []), p)

def __pl_path_expanduser(p):
    return __pl_os_path_expanduser(p)

def __pl_path_as_posix(p):
    return p

def __pl_path_with_name(p, name):
    parent = __pl_pathf_parent(p)
    if parent == ".":
        return name
    return __pl_path_slash(parent, name)

def __pl_path_with_suffix(p, suffix):
    return __pl_path_with_name(p, __pl_pathf_stem(p) + suffix)

def __pl_path_with_stem(p, stem):
    return __pl_path_with_name(p, stem + __pl_pathf_suffix(p))

def __pl_path_joinpath(p, *more):
    return __pl_pathlib_clean(__pl_os_path_join(p, *more))

def __pl_path_relative_to(p, other):
    base = __pl_pathlib_clean(str(other))
    if base == "." and not p.startswith("/"):
        return p
    if p == base:
        return "."
    lead = base
    if base != "/":
        lead = base + "/"
    if not p.startswith(lead):
        raise ValueError("'" + p + "' is not in the subpath of '" + base + "'")
    return p[len(lead):]

def __pl_path_is_relative_to(p, other):
    base = __pl_pathlib_clean(str(other))
    return p == base or base == "." or p.startswith(base.rstrip("/") + "/")

#: shutil
def __pl_shutil_copy(src, dst):
    return __py_sys("copy", [src, dst])

def __pl_shutil_copy2(src, dst):
    return __py_sys("copy", [src, dst])

def __pl_shutil_copyfile(src, dst):
    return __py_sys("copy", [src, dst])

def __pl_shutil_copytree(src, dst, dirs_exist_ok=False):
    return __py_sys("copytree", [src, dst, dirs_exist_ok])

def __pl_shutil_move(src, dst):
    return __py_sys("move", [src, dst])

def __pl_shutil_rmtree(path, ignore_errors=False):
    if ignore_errors and not __py_sys("exists", [path]):
        return None
    __py_sys("rmtree", [path])

def __pl_shutil_which(cmd):
    return __py_sys("which", [cmd])

#: tempfile
class __pl_tempfile_TemporaryDirectory:
    def __init__(self, suffix="", prefix="tmp", dir=None):
        self.name = __py_sys("mkdtemp", [prefix, suffix, dir])
    def __enter__(self):
        return self.name
    def __exit__(self, kind, value, trace):
        if __py_sys("exists", [self.name]):
            __py_sys("rmtree", [self.name])
    def cleanup(self):
        if __py_sys("exists", [self.name]):
            __py_sys("rmtree", [self.name])

def __pl_tempfile_mkdtemp(suffix="", prefix="tmp", dir=None):
    return __py_sys("mkdtemp", [prefix, suffix, dir])

def __pl_tempfile_mkstemp(suffix="", prefix="tmp", dir=None):
    return [0, __py_sys("mkstemp", [prefix, suffix, dir])]

def __pl_tempfile_gettempdir():
    return __py_sys("tempdir", [])

#: stat
def __pl_stat_S_IFMT(mode):
    return mode & 61440

def __pl_stat_S_IMODE(mode):
    return mode & 4095

def __pl_stat_S_ISREG(mode):
    return mode & 61440 == 32768

def __pl_stat_S_ISDIR(mode):
    return mode & 61440 == 16384

def __pl_stat_S_ISLNK(mode):
    return mode & 61440 == 40960

def __pl_stat_filemode(mode):
    kinds = {32768: "-", 16384: "d", 40960: "l", 4096: "p", 8192: "c", 24576: "b", 49152: "s"}
    out = kinds.get(mode & 61440, "?")
    for i in range(3):
        bits = (mode >> (6 - 3 * i)) & 7
        out += "r" if bits & 4 else "-"
        out += "w" if bits & 2 else "-"
        special = (mode >> (11 - i)) & 1
        letter = "sst"[i]
        if special:
            out += letter if bits & 1 else letter.upper()
        else:
            out += "x" if bits & 1 else "-"
    return out

def __plc_stat_S_IRUSR():
    return 256

def __plc_stat_S_IWUSR():
    return 128

def __plc_stat_S_IXUSR():
    return 64

def __plc_stat_S_IXGRP():
    return 8

def __plc_stat_S_IXOTH():
    return 1

#: filecmp
def __pl_filecmp_cmp(f1, f2, shallow=True):
    a = __py_sys("stat", [f1])
    b = __py_sys("stat", [f2])
    if a[0] != b[0] or a[2] & 61440 != 32768 or b[2] & 61440 != 32768:
        return False
    if shallow and a[1] == b[1]:
        return True
    return __py_sys("digest", [f1, "sha256"]) == __py_sys("digest", [f2, "sha256"])

#: html
def __pl_html_escape(s, quote=True):
    s = s.replace("&", "&amp;").replace("<", "&lt;").replace(">", "&gt;")
    if quote:
        s = s.replace('"', "&quot;").replace("'", "&#x27;")
    return s

#: concurrent.futures
class __pl_concurrent_futures_Future:
    def __init__(self, value, error):
        self.value = value
        self.error = error
    def result(self, timeout=None):
        if self.error is not None:
            raise self.error
        return self.value
    def done(self):
        return True

class __pl_concurrent_futures_ThreadPoolExecutor:
    def __init__(self, max_workers=None):
        self.max_workers = max_workers
    def __enter__(self):
        return self
    def __exit__(self, kind, value, trace):
        return False
    def shutdown(self, wait=True):
        pass
    def submit(self, fn, *args, **kwargs):
        try:
            return __pl_concurrent_futures_Future(fn(*args, **kwargs), None)
        except Exception as e:
            return __pl_concurrent_futures_Future(None, type(e).__name__ + ": " + str(e))
    def map(self, fn, *iterables, timeout=None, chunksize=1):
        return [fn(*xs) for xs in zip(*iterables)]

def __pl_concurrent_futures_as_completed(fs, timeout=None):
    return [f for f in fs]

#: subprocess
def __pl_subprocess_into(target, data):
    if type(target) == "Map" and "__file" in target:
        __py_append(target["__file"], data)
    else:
        __py_fwrite(target, data)

class __pl_subprocess_CompletedProcess:
    def __init__(self, args, returncode, stdout=None, stderr=None):
        self.args = args
        self.returncode = returncode
        self.stdout = stdout
        self.stderr = stderr
    def check_returncode(self):
        if self.returncode != 0:
            __pl_subprocess_fail(self.args, self.returncode, self.stdout, self.stderr)

def __pl_subprocess_fail(args, code, out, err):
    text = __pl_subprocess_failed(args, code)
    __py_lib("keep", [text, {"returncode": code, "cmd": args, "stdout": out, "output": out, "stderr": err}])
    raise CalledProcessError(text)

def __pl_subprocess_failed(args, code):
    shown = args
    if type(args) == "String":
        shown = "'" + args + "'"
    else:
        shown = "'[" + ", ".join(["'" + str(a) + "'" for a in args]) + "]'"
    if code < 0:
        return "Command " + shown + " died with signal " + str(-code) + "."
    return "Command " + shown + " returned non-zero exit status " + str(code) + "."

def __pl_subprocess_run(args, capture_output=False, text=None, shell=False, cwd=None, env=None, input=None, timeout=None, check=False, stdout=None, stderr=None, stdin=None, encoding=None, errors=None, universal_newlines=None):
    if stdin == -3 and input is None:
        input = ""
    elif type(stdin) == "List" and input is None:
        input = __py_b_fread(stdin)
    r = __py_sys("run", [args, shell, cwd, env, input, timeout, not text and not universal_newlines and encoding is None and errors is None])
    if r[0] is None:
        raise TimeoutError("Command '" + str(args) + "' timed out after " + str(timeout) + " seconds")
    out = r[1]
    err = r[2]
    if stderr == -2:
        out = out + err
        err = None
    elif not capture_output and stderr != -1:
        if stderr is None:
            __py_err(err)
        elif stderr != -3:
            __pl_subprocess_into(stderr, err)
        err = None
    if not capture_output and stdout != -1:
        if stdout is None:
            __py_out(out)
        elif stdout != -3:
            __pl_subprocess_into(stdout, out)
        out = None
    if check and r[0] != 0:
        __pl_subprocess_fail(args, r[0], out, err)
    return __pl_subprocess_CompletedProcess(args, r[0], out, err)

def __pl_subprocess_check_output(args, text=None, shell=False, cwd=None, env=None, input=None, timeout=None, stderr=None, encoding=None, universal_newlines=None):
    r = __pl_subprocess_run(args, False, text or universal_newlines or encoding is not None, shell, cwd, env, input, timeout, True, -1, stderr)
    return r.stdout

def __pl_subprocess_check_call(args, shell=False, cwd=None, env=None, timeout=None, stdout=None, stderr=None):
    __pl_subprocess_run(args, False, True, shell, cwd, env, None, timeout, True, stdout, stderr)
    return 0

def __pl_subprocess_call(args, shell=False, cwd=None, env=None, timeout=None, stdout=None, stderr=None):
    return __pl_subprocess_run(args, False, True, shell, cwd, env, None, timeout, False, stdout, stderr).returncode

def __pl_subprocess_getoutput(cmd):
    r = __pl_subprocess_run(cmd, False, True, True, None, None, None, None, False, -1, -2)
    if r.stdout.endswith("\n"):
        return r.stdout[:-1]
    return r.stdout

def __plc_subprocess_PIPE():
    return -1

def __plc_subprocess_STDOUT():
    return -2

def __plc_subprocess_DEVNULL():
    return -3

def __pl_shlex_quote(s):
    if s == "":
        return "''"
    for c in s:
        if not (c in "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789@%+=:,./-_"):
            return "'" + s.replace("'", "'\"'\"'") + "'"
    return s

def __pl_shlex_join(parts):
    return " ".join([__pl_shlex_quote(p) for p in parts])

def __pl_shlex_split(s):
    out = []
    word = ""
    open_word = False
    quote = ""
    i = 0
    while i < len(s):
        c = s[i]
        if quote != "":
            if c == quote:
                quote = ""
            elif c == "\\" and quote == "\"" and i + 1 < len(s) and s[i + 1] in "\"\\":
                i += 1
                word += s[i]
            else:
                word += c
        elif c == "'" or c == "\"":
            quote = c
            open_word = True
        elif c == "\\" and i + 1 < len(s):
            i += 1
            word += s[i]
            open_word = True
        elif c in " \t\n\r":
            if open_word:
                out.append(word)
                word = ""
                open_word = False
        else:
            word += c
            open_word = True
        i += 1
    if quote != "":
        raise ValueError("No closing quotation")
    if open_word:
        out.append(word)
    return out

#: csv
def __pl_csv_text(source):
    if type(source) == "String":
        return source
    lines = []
    for line in source:
        if line.endswith("\n"):
            lines.append(line)
        else:
            lines.append(line + "\n")
    return "".join(lines)

def __pl_csv_delimiter(delimiter, dialect):
    if dialect == "excel-tab":
        return "\t"
    return delimiter

def __pl_csv_reader(source, dialect="excel", delimiter=",", quotechar="\""):
    return __py_lib("csv_parse", [__pl_csv_text(source), __pl_csv_delimiter(delimiter, dialect), quotechar])

class __pl_csv_DictReader:
    def __init__(self, source, fieldnames=None, restkey=None, restval=None, dialect="excel", delimiter=",", quotechar="\""):
        rows = [r for r in __pl_csv_reader(source, dialect, delimiter, quotechar) if len(r) > 0]
        names = fieldnames
        if names is None:
            if len(rows) > 0:
                names = rows[0]
                rows = rows[1:]
            else:
                names = None
        self.fieldnames = names
        self.rows = [__pl_csv_row(names, r, restkey, restval) for r in rows]
    def __iter__(self):
        return self.rows

def __pl_csv_row(names, row, restkey, restval):
    out = {}
    i = 0
    n = len(row)
    for name in names:
        if i < n:
            out[name] = row[i]
        else:
            out[name] = restval
        i += 1
    if n > len(names):
        out[restkey] = row[len(names):]
    return out

class __pl_csv_writer:
    def __init__(self, target, dialect="excel", delimiter=",", quoting=0, lineterminator="\r\n"):
        self.target = target
        self.delimiter = __pl_csv_delimiter(delimiter, dialect)
        self.quoting = quoting
        self.end = lineterminator
    def writerow(self, row):
        __pl_csv_put(self.target, __py_lib("csv_line", [list(row), self.delimiter, self.quoting]) + self.end)
    def writerows(self, rows):
        for row in rows:
            __pl_csv_put(self.target, __py_lib("csv_line", [list(row), self.delimiter, self.quoting]) + self.end)

def __pl_csv_put(target, text):
    if type(target) == "Int":
        if target == 1:
            __py_out(text)
        else:
            __py_err(text)
    else:
        __py_fwrite(target, text)

class __pl_csv_DictWriter:
    def __init__(self, target, fieldnames, restval="", extrasaction="raise", dialect="excel", delimiter=",", quoting=0, lineterminator="\r\n"):
        self.target = target
        self.fieldnames = list(fieldnames)
        self.restval = restval
        self.extra = extrasaction
        self.delimiter = __pl_csv_delimiter(delimiter, dialect)
        self.quoting = quoting
        self.end = lineterminator
    def writeheader(self):
        __pl_csv_put(self.target, __py_lib("csv_line", [self.fieldnames, self.delimiter, self.quoting]) + self.end)
    def writerow(self, row):
        __pl_csv_put(self.target, __pl_csv_dict_line(self.fieldnames, row, self.restval, self.extra, self.delimiter, self.quoting) + self.end)
    def writerows(self, rows):
        for row in rows:
            __pl_csv_put(self.target, __pl_csv_dict_line(self.fieldnames, row, self.restval, self.extra, self.delimiter, self.quoting) + self.end)

def __pl_csv_dict_line(names, row, restval, extra, delimiter, quoting):
    if extra == "raise":
        wrong = [k for k in row if not (k in names)]
        if len(wrong) > 0:
            raise ValueError("dict contains fields not in fieldnames: " + ", ".join(["'" + str(k) + "'" for k in wrong]))
    return __py_lib("csv_line", [[row[k] if k in row else restval for k in names], delimiter, quoting])

def __plc_csv_QUOTE_MINIMAL():
    return 0

def __plc_csv_QUOTE_ALL():
    return 1

def __plc_csv_QUOTE_NONNUMERIC():
    return 2

def __plc_csv_QUOTE_NONE():
    return 3

#: itertools
def __pl_itertools_chain(*parts):
    out = []
    for p in parts:
        for x in p:
            out.append(x)
    return out

def __pl_itertools_chain_from_iterable(parts):
    out = []
    for p in parts:
        for x in p:
            out.append(x)
    return out

def __pl_itertools_combinations(iterable, r):
    pool = list(iterable)
    n = len(pool)
    out = []
    if r > n:
        return out
    at = [i for i in range(r)]
    while True:
        out.append(tuple([pool[i] for i in at]))
        i = r - 1
        while i >= 0 and at[i] == i + n - r:
            i -= 1
        if i < 0:
            return out
        at[i] += 1
        j = i + 1
        while j < r:
            at[j] = at[j - 1] + 1
            j += 1

def __pl_itertools_combinations_with_replacement(iterable, r):
    pool = list(iterable)
    n = len(pool)
    out = []
    if n == 0 and r > 0:
        return out
    at = [0 for i in range(r)]
    while True:
        out.append(tuple([pool[i] for i in at]))
        i = r - 1
        while i >= 0 and at[i] == n - 1:
            i -= 1
        if i < 0:
            return out
        v = at[i] + 1
        while i < r:
            at[i] = v
            i += 1

def __pl_itertools_permutations(iterable, r=None):
    pool = list(iterable)
    n = len(pool)
    k = n
    if r is not None:
        k = r
    out = []
    if k > n:
        return out
    # Python's own order and steps: each pass swaps two places or turns a tail once.
    at = [i for i in range(n)]
    cycles = [n - i for i in range(k)]
    out.append(tuple([pool[at[x]] for x in range(k)]))
    while n > 0:
        i = k - 1
        while i >= 0:
            cycles[i] -= 1
            if cycles[i] == 0:
                first = at[i]
                j = i
                while j < n - 1:
                    at[j] = at[j + 1]
                    j += 1
                at[n - 1] = first
                cycles[i] = n - i
                i -= 1
            else:
                j = n - cycles[i]
                t = at[i]
                at[i] = at[j]
                at[j] = t
                out.append(tuple([pool[at[x]] for x in range(k)]))
                break
        if i < 0:
            return out
    return out

def __pl_itertools_product(*parts, repeat=1):
    pools = []
    k = 0
    while k < repeat:
        for p in parts:
            pools.append(list(p))
        k += 1
    out = [[]]
    for pool in pools:
        longer = []
        for have in out:
            for x in pool:
                longer.append(have + [x])
        out = longer
    return [tuple(have) for have in out]

def __pl_itertools_accumulate(iterable, func=None, initial=None):
    out = []
    started = False
    total = None
    if initial is not None:
        total = initial
        started = True
        out.append(total)
    for x in iterable:
        if not started:
            total = x
            started = True
        elif func is None:
            total = total + x
        else:
            total = func(total, x)
        out.append(total)
    return out

def __pl_itertools_groupby(iterable, key=None):
    out = []
    first = True
    last = None
    group = []
    for x in iterable:
        k = x
        if key is not None:
            k = key(x)
        if first:
            first = False
        elif k != last:
            out.append(tuple([last, group]))
            group = []
        last = k
        group.append(x)
    if not first:
        out.append(tuple([last, group]))
    return out

def __pl_gen_next(it, default, has_default):
    if it["at"] >= len(it["items"]) and not it["done"]:
        budget = max(16, it["budget"] * 2)
        __py_setgenb(budget)
        make = it["make"]
        items = make()
        it["done"] = len(items) < budget
        it["budget"] = budget
        it["items"] = items
    if it["at"] < len(it["items"]):
        v = it["items"][it["at"]]
        it["at"] += 1
        return v
    if has_default:
        return default
    raise StopIteration

def __pl_itertools_count(start=0, step=1):
    n = start
    while True:
        yield n
        n += step

def __pl_itertools_cycle(iterable):
    items = list(iterable)
    if not items:
        return
    while True:
        for x in items:
            yield x

def __pl_itertools_islice(iterable, start, stop=(), step=1):
    items = list(iterable)
    if stop == ():
        return items[:start]
    out = []
    i = start
    n = len(items)
    if stop is not None and stop < n:
        n = stop
    while i < n:
        out.append(items[i])
        i += step
    return out

def __pl_itertools_zip_longest(*parts, fillvalue=None):
    lists = [list(p) for p in parts]
    out = []
    n = 0
    for l in lists:
        if len(l) > n:
            n = len(l)
    i = 0
    while i < n:
        out.append(tuple([l[i] if i < len(l) else fillvalue for l in lists]))
        i += 1
    return out

def __pl_itertools_takewhile(predicate, iterable):
    out = []
    for x in iterable:
        if not predicate(x):
            return out
        out.append(x)
    return out

def __pl_itertools_dropwhile(predicate, iterable):
    out = []
    going = False
    for x in iterable:
        if not going and not predicate(x):
            going = True
        if going:
            out.append(x)
    return out

def __pl_itertools_starmap(function, iterable):
    return [function(*args) for args in iterable]

def __pl_itertools_repeat(object, times):
    return [object for _ in range(times)]

def __pl_itertools_pairwise(iterable):
    items = list(iterable)
    return [tuple([items[i], items[i + 1]]) for i in range(len(items) - 1)]

def __pl_itertools_batched(iterable, n):
    items = list(iterable)
    return [tuple(items[i:i + n]) for i in range(0, len(items), n)]

def __pl_functools_reduce(function, iterable, initial=()):
    started = initial != ()
    total = initial
    for x in iterable:
        if started:
            total = function(total, x)
        else:
            total = x
            started = True
    if not started:
        raise TypeError("reduce() of empty iterable with no initial value")
    return total

#: string
def __plc_string_ascii_lowercase():
    return "abcdefghijklmnopqrstuvwxyz"

def __plc_string_ascii_uppercase():
    return "ABCDEFGHIJKLMNOPQRSTUVWXYZ"

def __plc_string_ascii_letters():
    return "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ"

def __plc_string_digits():
    return "0123456789"

def __plc_string_hexdigits():
    return "0123456789abcdefABCDEF"

def __plc_string_punctuation():
    return "!\"#$%&'()*+,-./:;<=>?@[\\]^_`{|}~"

def __plc_string_whitespace():
    return " \t\n\r\v\f"

#: textwrap
def __pl_textwrap_dedent(text):
    lines = text.split("\n")
    margin = None
    for line in lines:
        if line.strip() == "":
            continue
        lead = line[:len(line) - len(line.lstrip(" \t"))]
        if margin is None:
            margin = lead
        else:
            n = 0
            while n < len(margin) and n < len(lead) and margin[n] == lead[n]:
                n += 1
            margin = margin[:n]
    cut = 0
    if margin is not None:
        cut = len(margin)
    return "\n".join(["" if line.strip() == "" else line[cut:] for line in lines])

def __pl_textwrap_indent(text, prefix):
    lines = text.split("\n")
    return "\n".join([line if line.strip() == "" else prefix + line for line in lines])

def __pl_textwrap_wrap(text, width=70, initial_indent="", subsequent_indent=""):
    out = []
    line = initial_indent
    empty = True
    for word in text.split():
        w = word
        if not empty and len(line) + 1 + len(w) > width:
            out.append(line)
            line = subsequent_indent
            empty = True
        while empty and len(line) + len(w) > width and width > len(line):
            room = width - len(line)
            out.append(line + w[:room])
            w = w[room:]
            line = subsequent_indent
        if w == "":
            continue
        if empty:
            line = line + w
        else:
            line = line + " " + w
        empty = False
    if not empty:
        out.append(line)
    return out

def __pl_textwrap_fill(text, width=70, initial_indent="", subsequent_indent=""):
    return "\n".join(__pl_textwrap_wrap(text, width, initial_indent, subsequent_indent))

def __pl_textwrap_shorten(text, width, placeholder=" [...]"):
    words = text.split()
    whole = " ".join(words)
    if len(whole) <= width:
        return whole
    while len(words) > 0:
        words.pop()
        short = " ".join(words) + placeholder
        if len(short) <= width:
            return short.strip()
    return placeholder.strip()

#: random
def __pl_random_seed(a=None):
    __py_lib("rnd_seed", [a])

def __pl_random_random():
    return __py_random()

def __pl_random_getrandbits(k):
    return __py_lib("rnd_bits", [k])

def __pl_random_randrange(start, stop=None, step=1):
    if stop is None:
        return __py_below(start)
    if step == 1:
        return start + __py_below(stop - start)
    if step > 0:
        n = (stop - start + step - 1) // step
    else:
        n = (start - stop - step - 1) // (-step)
    return start + step * __py_below(n)

def __pl_random_randint(a, b):
    return a + __py_below(b - a + 1)

def __pl_random_uniform(a, b):
    return a + (b - a) * __py_random()

def __pl_random_gauss(mu=0.0, sigma=1.0):
    return __py_lib("rnd_gauss", [mu, sigma])

def __pl_random_choice(seq):
    if len(seq) == 0:
        raise IndexError("Cannot choose from an empty sequence")
    return seq[__py_below(len(seq))]

def __pl_random_choices(population, weights=None, k=1):
    out = []
    n = len(population)
    if weights is None:
        for _ in range(k):
            out.append(population[int(__py_random() * n)])
        return out
    sums = []
    total = 0
    for w in weights:
        total = total + w
        sums.append(total)
    for _ in range(k):
        x = __py_random() * (total + 0.0)
        i = 0
        while i < n - 1 and sums[i] <= x:
            i += 1
        out.append(population[i])
    return out

def __pl_random_sample(population, k):
    return __py_lib("rnd_sample", [list(population), k])

def __pl_random_shuffle(x):
    mixed = __py_lib("rnd_shuffle", [x])
    i = 0
    while i < len(x):
        x[i] = mixed[i]
        i += 1

#: hashlib
class __pl_hashlib_hash:
    def __init__(self, name, data):
        self.name = name
        self.data = data
    def hexdigest(self):
        return __py_lib("digest", [self.name, self.data])
    def update(self, more):
        if len(self.data) == 0:
            self.data = more
        else:
            self.data = self.data + more

class __pl_hashlib_filehash:
    def __init__(self, name, path):
        self.name = name
        self.path = path
    def hexdigest(self):
        return __py_sys("digest", [self.path, self.name])

def __pl_hashlib_digest(h):
    return __py_lib("b_fromhex", [h.hexdigest()])

def __pl_hashlib_new(name, data=""):
    return __pl_hashlib_hash(name, data)

def __pl_hashlib_md5(data="", usedforsecurity=True):
    return __pl_hashlib_hash("md5", data)

def __pl_hashlib_sha1(data="", usedforsecurity=True):
    return __pl_hashlib_hash("sha1", data)

def __pl_hashlib_sha224(data=""):
    return __pl_hashlib_hash("sha224", data)

def __pl_hashlib_sha256(data=""):
    return __pl_hashlib_hash("sha256", data)

def __pl_hashlib_sha384(data=""):
    return __pl_hashlib_hash("sha384", data)

def __pl_hashlib_sha512(data=""):
    return __pl_hashlib_hash("sha512", data)

#: base64
def __pl_base64_b64encode(s):
    return __py_lib("b64encode", [s])

def __pl_base64_b64decode(s):
    return __py_lib("b64decode", [s])

def __pl_base64_urlsafe_b64encode(s):
    return __py_lib("b64url", [s])

def __pl_base64_urlsafe_b64decode(s):
    return __py_lib("b64urldecode", [s])

#: urllib
class __pl_urllib_parse_ParseResult:
    def __init__(self, scheme, netloc, path, query, fragment):
        self.scheme = scheme
        self.netloc = netloc
        self.path = path
        self.params = ""
        self.query = query
        self.fragment = fragment
        host = netloc[netloc.rfind("@") + 1:]
        self.port = None
        self.hostname = None
        colon = host.rfind(":")
        if colon >= 0 and host[colon + 1:].isdigit():
            self.port = int(host[colon + 1:])
            host = host[:colon]
        if host != "":
            self.hostname = host.lower()
    def geturl(self):
        out = self.path
        if self.netloc != "":
            out = "//" + self.netloc + out
        if self.scheme != "":
            out = self.scheme + ":" + out
        if self.query != "":
            out = out + "?" + self.query
        if self.fragment != "":
            out = out + "#" + self.fragment
        return out

def __pl_urllib_parse_urlparse(url):
    rest = url
    fragment = ""
    query = ""
    scheme = ""
    netloc = ""
    i = rest.find("#")
    if i >= 0:
        fragment = rest[i + 1:]
        rest = rest[:i]
    i = rest.find("?")
    if i >= 0:
        query = rest[i + 1:]
        rest = rest[:i]
    i = rest.find(":")
    if i > 0 and rest[0].isalpha():
        head = rest[:i]
        if head.replace("+", "").replace("-", "").replace(".", "").isalnum():
            scheme = head.lower()
            rest = rest[i + 1:]
    if rest.startswith("//"):
        rest = rest[2:]
        i = rest.find("/")
        if i < 0:
            i = len(rest)
        netloc = rest[:i]
        rest = rest[i:]
    return __pl_urllib_parse_ParseResult(scheme, netloc, rest, query, fragment)

def __pl_urllib_parse_urlsplit(url):
    return __pl_urllib_parse_urlparse(url)

def __pl_urllib_parse_quote(string, safe="/"):
    return __py_lib("quote", [string, safe])

def __pl_urllib_parse_quote_plus(string, safe=""):
    return __py_lib("quote", [string, safe + " "]).replace(" ", "+")

def __pl_urllib_parse_unquote(string):
    return __py_lib("unquote", [string])

def __pl_urllib_parse_unquote_plus(string):
    return __py_lib("unquote", [string.replace("+", " ")])

def __pl_urllib_parse_urlencode(query, doseq=False):
    pairs = query
    if type(query) == "Map":
        pairs = [[k, query[k]] for k in query]
    out = []
    for p in pairs:
        values = [p[1]]
        if doseq and type(p[1]) == "List":
            values = p[1]
        for v in values:
            out.append(__pl_urllib_parse_quote_plus(str(p[0])) + "=" + __pl_urllib_parse_quote_plus(str(v)))
    return "&".join(out)

def __pl_urllib_parse_parse_qsl(qs, keep_blank_values=False):
    out = []
    for pair in qs.split("&"):
        if pair == "":
            continue
        i = pair.find("=")
        key = pair
        value = ""
        if i >= 0:
            key = pair[:i]
            value = pair[i + 1:]
        if value != "" or keep_blank_values:
            out.append([__pl_urllib_parse_unquote_plus(key), __pl_urllib_parse_unquote_plus(value)])
    return out

def __pl_urllib_parse_parse_qs(qs, keep_blank_values=False):
    out = {}
    for p in __pl_urllib_parse_parse_qsl(qs, keep_blank_values):
        if not (p[0] in out):
            out[p[0]] = []
        out[p[0]].append(p[1])
    return out

def __pl_urllib_parse_urljoin(base, url):
    if url == "":
        return base
    b = __pl_urllib_parse_urlparse(base)
    u = __pl_urllib_parse_urlparse(url)
    if u.scheme != "" and u.scheme != b.scheme:
        return url
    if u.netloc != "":
        return __pl_urllib_parse_ParseResult(b.scheme, u.netloc, u.path, u.query, u.fragment).geturl()
    path = u.path
    query = u.query
    if path == "":
        path = b.path
        if query == "":
            query = b.query
    elif not path.startswith("/"):
        path = b.path[:b.path.rfind("/") + 1] + path
        if b.netloc != "" and not path.startswith("/"):
            path = "/" + path
    out = []
    parts = path.split("/")
    i = 0
    for part in parts:
        i += 1
        last = i == len(parts)
        if part == ".":
            if last:
                out.append("")
        elif part == "..":
            if len(out) > 1:
                out.pop()
            if last:
                out.append("")
        else:
            out.append(part)
    return __pl_urllib_parse_ParseResult(b.scheme, b.netloc, "/".join(out), query, u.fragment).geturl()

#: time
def __pl_time_sleep(secs):
    __py_lib("sleep", [secs])

def __pl_time_time_ns():
    return __py_lib("now_us", []) * 1000

def __pl_time_perf_counter_ns():
    return __py_lib("now_us", []) * 1000

def __pl_time_process_time():
    return __py_now()

def __pl_time_strftime(format, t=None):
    when = t
    if t is None:
        when = __pl_time_localtime(None)
    return __py_lib("strftime", [when, format])

def __pl_time_localtime(secs=None):
    now = secs
    if secs is None:
        now = __py_lib("now_us", []) // 1000000
    now = int(now)
    now = now + __py_lib("local_offset", [now])
    return __py_lib("moment_text", [now // 86400, (now - now // 86400 * 86400) * 1000000, None])

def __pl_time_gmtime(secs=None):
    now = secs
    if secs is None:
        now = __py_lib("now_us", []) // 1000000
    now = int(now)
    return __py_lib("moment_text", [now // 86400, (now - now // 86400 * 86400) * 1000000, None])

#: datetime
class __pl_datetime_timedelta:
    def __init__(self, days=0, seconds=0, microseconds=0, milliseconds=0, minutes=0, hours=0, weeks=0):
        whole = (days + weeks * 7) * 86400 + hours * 3600 + minutes * 60 + seconds
        self.us = int(round(whole * 1000000 + milliseconds * 1000 + microseconds))
        self.days = self.us // 86400000000
        self.seconds = (self.us - self.days * 86400000000) // 1000000
        self.microseconds = self.us - self.days * 86400000000 - self.seconds * 1000000
    def total_seconds(self):
        return self.us * 1.0 / 1000000.0
    def __str__(self):
        s = self.seconds
        m = s // 60
        h = m // 60
        out = str(h) + ":" + str(m - h * 60).zfill(2) + ":" + str(s - m * 60).zfill(2)
        if self.microseconds > 0:
            out = out + "." + str(self.microseconds).zfill(6)
        if self.days == 1 or self.days == -1:
            return str(self.days) + " day, " + out
        if self.days != 0:
            return str(self.days) + " days, " + out
        return out
    def __repr__(self):
        parts = []
        if self.days != 0:
            parts.append("days=" + str(self.days))
        if self.seconds != 0:
            parts.append("seconds=" + str(self.seconds))
        if self.microseconds != 0:
            parts.append("microseconds=" + str(self.microseconds))
        if len(parts) == 0:
            parts.append("0")
        return "datetime.timedelta(" + ", ".join(parts) + ")"
    def __add__(self, o):
        if type(o) == "String":
            return __pl_datetime_shift(o, self.us)
        return __pl_datetime_timedelta(0, 0, self.us + o.us)
    def __radd__(self, o):
        if type(o) == "Int":
            return self
        return __pl_datetime_shift(o, self.us)
    def __sub__(self, o):
        return __pl_datetime_timedelta(0, 0, self.us - o.us)
    def __rsub__(self, o):
        return __pl_datetime_shift(o, -self.us)
    def __mul__(self, n):
        return __pl_datetime_timedelta(0, 0, self.us * n)
    def __rmul__(self, n):
        return __pl_datetime_timedelta(0, 0, self.us * n)
    def __truediv__(self, o):
        if type(o) == "Int" or type(o) == "Float":
            return __pl_datetime_timedelta(0, 0, self.us * 1.0 / o)
        return self.us * 1.0 / o.us
    def __floordiv__(self, o):
        if type(o) == "Int":
            return __pl_datetime_timedelta(0, 0, self.us // o)
        return self.us // o.us
    def __neg__(self):
        return __pl_datetime_timedelta(0, 0, -self.us)
    def __lt__(self, o):
        return self.us < o.us
    def __le__(self, o):
        return self.us <= o.us
    def __gt__(self, o):
        return self.us > o.us
    def __ge__(self, o):
        return self.us >= o.us
    def __eq__(self, o):
        return type(o) == type(self) and self.us == o.us

def __pl_datetime_shift(when, us):
    m = __py_lib("moment", [when])
    if m[1] is None:
        return __py_lib("moment_text", [m[0] + us // 86400000000, None, None])
    total = m[0] * 86400000000 + m[1] + us
    day = total // 86400000000
    return __py_lib("moment_text", [day, total - day * 86400000000, m[2]])

def __pl_datetime_minus(a, b):
    if type(a) != "String" or type(b) != "String":
        return a - b
    x = __py_lib("moment", [a])
    y = __py_lib("moment", [b])
    if (x[1] is None) != (y[1] is None):
        raise TypeError("a date and a datetime cannot be subtracted")
    if (x[2] is None) != (y[2] is None):
        raise TypeError("can't subtract offset-naive and offset-aware datetimes")
    us = (x[0] - y[0]) * 86400000000
    if x[1] is not None:
        us = us + x[1] - y[1]
    if x[2] is not None:
        us = us - (x[2] - y[2]) * 1000000
    return __pl_datetime_timedelta(0, 0, us)

def __pl_datetime_date(year, month, day):
    return __py_lib("moment_text", [__py_lib("days", [year, month, day]), None, None])

def __pl_datetime_date_today():
    return __pl_datetime_datetime_now()[:10]

def __pl_datetime_date_fromisoformat(s):
    __py_lib("moment", [s])
    return s[:10]

def __pl_datetime_date_fromtimestamp(t):
    return __pl_time_localtime(t)[:10]

def __pl_datetime_datetime(year, month, day, hour=0, minute=0, second=0, microsecond=0, tzinfo=None):
    if hour < 0 or hour > 23:
        raise ValueError("hour must be in 0..23")
    if minute < 0 or minute > 59:
        raise ValueError("minute must be in 0..59")
    if second < 0 or second > 59:
        raise ValueError("second must be in 0..59")
    us = ((hour * 60 + minute) * 60 + second) * 1000000 + microsecond
    return __py_lib("moment_text", [__py_lib("days", [year, month, day]), us, __pl_datetime_ahead(tzinfo)])

def __pl_datetime_ahead(tz):
    if tz is None:
        return None
    return tz.ahead

class __pl_datetime_timezone:
    def __init__(self, offset, name=None):
        self.ahead = offset.us // 1000000

def __plc_datetime_timezone_utc():
    return __pl_datetime_timezone(__pl_datetime_timedelta())

def __plc_datetime_UTC():
    return __pl_datetime_timezone(__pl_datetime_timedelta())

def __pl_datetime_from_us(us, tz):
    if tz is None:
        ahead = __py_lib("local_offset", [us // 1000000])
        shown = None
    else:
        ahead = tz.ahead
        shown = ahead
    total = us + ahead * 1000000
    day = total // 86400000000
    return __py_lib("moment_text", [day, total - day * 86400000000, shown])

def __pl_datetime_datetime_now(tz=None):
    return __pl_datetime_from_us(__py_lib("now_us", []), tz)

def __pl_datetime_datetime_today():
    return __pl_datetime_from_us(__py_lib("now_us", []), None)

def __pl_datetime_datetime_utcnow():
    return __pl_datetime_from_us(__py_lib("now_us", []), __plc_datetime_UTC()).split("+")[0]

def __pl_datetime_datetime_fromtimestamp(t, tz=None):
    return __pl_datetime_from_us(int(round(t * 1000000)), tz)

def __pl_datetime_datetime_fromisoformat(s):
    m = __py_lib("moment", [s])
    us = m[1]
    if us is None:
        us = 0
    return __py_lib("moment_text", [m[0], us, m[2]])

def __pl_datetime_datetime_strptime(s, format):
    return __py_lib("strptime", [s, format])

def __pl_datetime_datetime_combine(d, t):
    return d + " " + t

def __pl_dt_strftime(d, format):
    return __py_lib("strftime", [d, format])

def __pl_dt_isoformat(d, sep="T", timespec="auto"):
    if timespec == "seconds" and len(d) > 19:
        cut = 19
        if d[19] == ".":
            cut = 26
        return d[:10] + sep + d[11:19] + d[cut:]
    if timespec == "minutes":
        return d[:10] + sep + d[11:16]
    if len(d) == 10:
        return d
    return d[:10] + sep + d[11:]

def __pl_dt_weekday(d):
    n = __py_lib("moment", [d])[0] + 3
    return n - n // 7 * 7

def __pl_dt_isoweekday(d):
    return __pl_dt_weekday(d) + 1

def __pl_dt_isocalendar(d):
    return __py_lib("isocalendar", [d])

def __pl_dt_toordinal(d):
    return __py_lib("moment", [d])[0] + 719163

def __pl_dt_timestamp(d):
    m = __py_lib("moment", [d])
    seconds = m[0] * 86400 + m[1] // 1000000
    ahead = m[2]
    if ahead is None:
        ahead = __py_lib("local_offset", [seconds - __py_lib("local_offset", [seconds])])
    return seconds - ahead + (m[1] - m[1] // 1000000 * 1000000) * 1.0 / 1000000.0

def __pl_dt_date(d):
    return d[:10]

def __pl_dt_time(d):
    return d[11:]

def __pl_dt_astimezone(d, tz=None):
    m = __py_lib("moment", [d])
    ahead = m[2]
    seconds = m[0] * 86400 + m[1] // 1000000
    if ahead is None:
        ahead = __py_lib("local_offset", [seconds - __py_lib("local_offset", [seconds])])
    us = m[0] * 86400000000 + m[1] - ahead * 1000000
    if tz is None:
        far = __py_lib("local_offset", [us // 1000000])
        return __pl_datetime_from_us(us, __pl_datetime_timezone(__pl_datetime_timedelta(0, far)))
    return __pl_datetime_from_us(us, tz)

def __pl_dt_set(d, year=None, month=None, day=None, hour=None, minute=None, second=None, microsecond=None, tzinfo=()):
    m = __py_lib("moment", [d])
    y = m[3] if year is None else year
    mo = m[4] if month is None else month
    da = m[5] if day is None else day
    if m[1] is None:
        return __pl_datetime_date(y, mo, da)
    s = m[1] // 1000000
    h = s // 3600 if hour is None else hour
    mi = s // 60 - s // 3600 * 60 if minute is None else minute
    se = s - s // 60 * 60 if second is None else second
    us = m[1] - s * 1000000 if microsecond is None else microsecond
    whole = ((h * 60 + mi) * 60 + se) * 1000000 + us
    return __py_lib("moment_text", [__py_lib("days", [y, mo, da]), whole, m[2]])

def __pl_dtf_year(d):
    if type(d) != "String":
        return d.year
    return int(d[:4])

def __pl_dtf_month(d):
    if type(d) != "String":
        return d.month
    return int(d[5:7])

def __pl_dtf_day(d):
    if type(d) != "String":
        return d.day
    return int(d[8:10])

def __pl_dtf_hour(d):
    if type(d) != "String":
        return d.hour
    return int(d[11:13])

def __pl_dtf_minute(d):
    if type(d) != "String":
        return d.minute
    return int(d[14:16])

def __pl_dtf_second(d):
    if type(d) != "String":
        return d.second
    return int(d[17:19])

def __pl_dtf_microsecond(d):
    if type(d) != "String":
        return d.microsecond
    if len(d) > 19 and d[19] == ".":
        return int(d[20:26])
    return 0

#: argparse
class __pl_argparse_ArgumentParser:
    def __init__(self, prog=None, usage=None, description=None, epilog=None, formatter_class=None, add_help=True):
        self.prog = prog
        self.description = description
        self.epilog = epilog
        self.specs = []
    def add_argument(self, *names, action="store", nargs=None, const=None, default=None, type=None, choices=None, required=False, help=None, metavar=None, dest=None, version=None):
        self.specs.append(__pl_argparse_spec(names, action, nargs, const, default, type, choices, required, help, metavar, dest, version))
    def parse_args(self, args=None):
        got = __pl_argparse_parse(self.prog, self.description, self.epilog, self.specs, args)
        if len(got[1]) > 0:
            __pl_argparse_fail(self.prog, self.specs, "unrecognized arguments: " + " ".join(got[1]))
        return got[0]
    def parse_known_args(self, args=None):
        return __pl_argparse_parse(self.prog, self.description, self.epilog, self.specs, args)
    def error(self, message):
        __pl_argparse_fail(self.prog, self.specs, message)
    def print_help(self):
        __py_out(__pl_argparse_help(self.prog, self.description, self.epilog, self.specs))
    def format_help(self):
        return __pl_argparse_help(self.prog, self.description, self.epilog, self.specs)

def __pl_argparse_spec(names, action, nargs, const, default, kind, choices, required, help, metavar, dest, version):
    flags = [n for n in names if n.startswith("-")]
    name = dest
    if name is None:
        name = names[0]
        if len(flags) > 0:
            long = [f for f in flags if f.startswith("--")]
            name = flags[0].lstrip("-")
            if len(long) > 0:
                name = long[0].lstrip("-")
        name = name.replace("-", "_") if len(flags) > 0 else name
    first = default
    if default is None:
        if action == "store_true":
            first = False
        elif action == "store_false":
            first = True
    return {"flags": flags, "dest": name, "shown": names[0], "action": action, "nargs": nargs, "const": const, "default": first, "type": kind, "choices": choices, "required": required, "help": help, "metavar": metavar, "version": version}

def __pl_argparse_prog(prog):
    if prog is not None:
        return prog
    argv = __py_argv()
    if len(argv) == 0:
        return "prog"
    p = argv[0]
    return p[p.rfind("/") + 1:]

def __pl_argparse_meta(s):
    if s["metavar"] is not None:
        return s["metavar"]
    if s["choices"] is not None:
        return "{" + ",".join([str(c) for c in s["choices"]]) + "}"
    if len(s["flags"]) > 0:
        return s["dest"].upper()
    return s["dest"]

def __pl_argparse_values(s):
    m = __pl_argparse_meta(s)
    n = s["nargs"]
    if s["action"] == "store_true" or s["action"] == "store_false" or s["action"] == "count" or s["action"] == "store_const" or s["action"] == "version":
        return ""
    if n is None:
        return m
    if n == "?":
        return "[" + m + "]"
    if n == "*":
        return "[" + m + " ...]"
    if n == "+":
        return m + " [" + m + " ...]"
    return " ".join([m for _ in range(n)])

def __pl_argparse_usage(prog, specs):
    out = "usage: " + __pl_argparse_prog(prog) + " [-h]"
    for s in specs:
        if len(s["flags"]) > 0:
            one = (s["flags"][0] + " " + __pl_argparse_values(s)).strip()
            if not s["required"]:
                one = "[" + one + "]"
            out = out + " " + one
    for s in specs:
        if len(s["flags"]) == 0:
            out = out + " " + __pl_argparse_values(s)
    return out + "\n"

def __pl_argparse_fail(prog, specs, message):
    __py_err(__pl_argparse_usage(prog, specs) + __pl_argparse_prog(prog) + ": error: " + message + "\n")
    __py_exit(2)

def __pl_argparse_row(left, help):
    if help is None:
        return "  " + left + "\n"
    if len(left) > 20:
        return "  " + left + "\n" + " " * 24 + help + "\n"
    return "  " + left.ljust(22) + help + "\n"

def __pl_argparse_help(prog, description, epilog, specs):
    out = __pl_argparse_usage(prog, specs)
    if description is not None:
        out = out + "\n" + description.strip() + "\n"
    places = [s for s in specs if len(s["flags"]) == 0]
    if len(places) > 0:
        out = out + "\npositional arguments:\n"
        for s in places:
            out = out + __pl_argparse_row(__pl_argparse_meta(s), s["help"])
    out = out + "\noptions:\n" + __pl_argparse_row("-h, --help", "show this help message and exit")
    for s in specs:
        if len(s["flags"]) > 0:
            v = __pl_argparse_values(s)
            left = ", ".join([(f + " " + v).strip() for f in s["flags"]])
            help = s["help"]
            if help is not None:
                help = help.replace("%(default)s", str(s["default"]))
            out = out + __pl_argparse_row(left, help)
    if epilog is not None:
        out = out + "\n" + epilog.strip() + "\n"
    return out

def __pl_argparse_name(s):
    if len(s["flags"]) > 0:
        return "/".join(s["flags"])
    return __pl_argparse_meta(s)

def __pl_argparse_value(prog, specs, s, word):
    v = word
    kind = s["type"]
    if kind is not None:
        try:
            v = kind(word)
        except ValueError as e:
            if kind == int:
                __pl_argparse_fail(prog, specs, "argument " + __pl_argparse_name(s) + ": invalid int value: '" + word + "'")
            if kind == float:
                __pl_argparse_fail(prog, specs, "argument " + __pl_argparse_name(s) + ": invalid float value: '" + word + "'")
            __pl_argparse_fail(prog, specs, "argument " + __pl_argparse_name(s) + ": invalid value: '" + word + "'")
    if s["choices"] is not None and not (v in s["choices"]):
        shown = ", ".join(["'" + c + "'" if type(c) == "String" else str(c) for c in s["choices"]])
        __pl_argparse_fail(prog, specs, "argument " + __pl_argparse_name(s) + ": invalid choice: '" + word + "' (choose from " + shown + ")")
    return v

def __pl_argparse_find(specs, flag):
    for s in specs:
        if flag in s["flags"]:
            return s
    if flag.startswith("--") and len(flag) > 2:
        near = [s for s in specs if any([f.startswith(flag) for f in s["flags"]])]
        if len(near) == 1:
            return near[0]
    return None

def __pl_argparse_is_flag(word, specs):
    if not word.startswith("-") or word == "-":
        return False
    if word[1:].replace(".", "").isdigit():
        return False
    return not (" " in word)

def __pl_argparse_parse(prog, description, epilog, specs, args):
    words = args
    if args is None:
        words = __py_argv()[1:]
    words = [str(w) for w in words]
    out = {}
    for s in specs:
        if s["action"] != "version":
            d = s["default"]
            if type(d) == "String" and s["type"] is not None:
                d = __pl_argparse_value(prog, specs, s, d)
            out[s["dest"]] = d
    seen = []
    loose = []
    unknown = []
    i = 0
    n = len(words)
    only_places = False
    while i < n:
        w = words[i]
        i += 1
        if only_places or not __pl_argparse_is_flag(w, specs):
            loose.append(w)
            continue
        if w == "--":
            only_places = True
            continue
        flag = w
        given = None
        if w.startswith("--") and "=" in w:
            given = w[w.find("=") + 1:]
            flag = w[:w.find("=")]
        s = __pl_argparse_find(specs, flag)
        if s is None and not w.startswith("--") and len(w) > 2:
            s = __pl_argparse_find(specs, w[:2])
            if s is not None:
                flag = w[:2]
                if __pl_argparse_values(s) == "":
                    words.insert(i, "-" + w[2:])
                    n += 1
                else:
                    given = w[2:]
        if s is None:
            if flag == "-h" or flag == "--help":
                __py_out(__pl_argparse_help(prog, description, epilog, specs))
                __py_exit(0)
            unknown.append(w)
            continue
        name = s["dest"]
        seen.append(name)
        action = s["action"]
        if action == "store_true":
            out[name] = True
        elif action == "store_false":
            out[name] = False
        elif action == "store_const":
            out[name] = s["const"]
        elif action == "count":
            out[name] = 1 if out[name] is None else out[name] + 1
        elif action == "version":
            __py_out(s["version"].replace("%(prog)s", __pl_argparse_prog(prog)) + "\n")
            __py_exit(0)
        else:
            nargs = s["nargs"]
            got = []
            if given is not None:
                got.append(given)
            else:
                most = 1
                if nargs == "*" or nargs == "+":
                    most = n
                elif type(nargs) == "Int":
                    most = nargs
                while i < n and len(got) < most and not __pl_argparse_is_flag(words[i], specs):
                    got.append(words[i])
                    i += 1
            values = [__pl_argparse_value(prog, specs, s, g) for g in got]
            value = values
            if nargs is None or nargs == "?":
                if len(values) > 0:
                    value = values[0]
                elif nargs == "?":
                    value = s["const"]
                else:
                    __pl_argparse_fail(prog, specs, "argument " + __pl_argparse_name(s) + ": expected one argument")
            elif nargs == "+" and len(values) == 0:
                __pl_argparse_fail(prog, specs, "argument " + __pl_argparse_name(s) + ": expected at least one argument")
            elif type(nargs) == "Int" and len(values) != nargs:
                __pl_argparse_fail(prog, specs, "argument " + __pl_argparse_name(s) + ": expected " + str(nargs) + " arguments")
            if action == "append":
                have = out[name]
                if have is None:
                    have = []
                out[name] = have + [value]
            else:
                out[name] = value
    places = [s for s in specs if len(s["flags"]) == 0]
    missing = []
    k = 0
    at = 0
    for s in places:
        k += 1
        need = 0
        for later in places[k:]:
            if later["nargs"] is None or later["nargs"] == "+":
                need += 1
            elif type(later["nargs"]) == "Int":
                need += later["nargs"]
        room = len(loose) - at - need
        nargs = s["nargs"]
        if nargs is None:
            if room < 1:
                missing.append(__pl_argparse_name(s))
            else:
                out[s["dest"]] = __pl_argparse_value(prog, specs, s, loose[at])
                at += 1
        elif nargs == "?":
            if room > 0:
                out[s["dest"]] = __pl_argparse_value(prog, specs, s, loose[at])
                at += 1
        else:
            take = room
            if type(nargs) == "Int":
                take = nargs
            if take > len(loose) - at or (nargs == "+" and take < 1):
                missing.append(__pl_argparse_name(s))
            else:
                if take > 0 or s["default"] is None:
                    out[s["dest"]] = [__pl_argparse_value(prog, specs, s, w) for w in loose[at:at + max(take, 0)]]
                at += max(take, 0)
    for s in specs:
        if s["required"] and not (s["dest"] in seen):
            missing.append(__pl_argparse_name(s))
    if len(missing) > 0:
        __pl_argparse_fail(prog, specs, "the following arguments are required: " + ", ".join(missing))
    return [out, unknown + loose[at:]]

def __plc_argparse_RawDescriptionHelpFormatter():
    return None

def __plc_argparse_RawTextHelpFormatter():
    return None

def __plc_argparse_ArgumentDefaultsHelpFormatter():
    return None

#: platform
def __pl_platform_system():
    p = __py_lib("platform", [])
    if p == "win32":
        return "Windows"
    if p == "darwin":
        return "Darwin"
    return "Linux"

def __plc_sys_platform():
    return __py_lib("platform", [])

def __plc_sys_maxsize():
    return 9223372036854775807

def __plc_sys_version_info():
    return (3, 12, 0, "final", 0)

def __plc_sys_version():
    return "3.12.0 (Ahsare)"

def __plc_sys_byteorder():
    return "little"

#: statistics
def __pl_statistics_mean(data):
    if len(data) == 0:
        raise StatisticsError("mean requires at least one data point")
    t = sum(data) * 1.0 / (len(data) * 1.0)
    if t == int(t) and all([type(x) == "Int" for x in data]):
        return int(t)
    return t

def __pl_statistics_fmean(data):
    return sum(data) * 1.0 / (len(data) * 1.0)

def __pl_statistics_median(data):
    s = sorted(data)
    n = len(s)
    if n == 0:
        raise StatisticsError("no median for empty data")
    if n % 2 == 1:
        return s[n // 2]
    return (s[n // 2 - 1] + s[n // 2]) * 1.0 / 2.0

def __pl_statistics_mode(data):
    counts = {}
    best = None
    for x in data:
        counts[x] = counts[x] + 1 if x in counts else 1
    for x in data:
        if best is None or counts[x] > counts[best]:
            best = x
    return best

def __pl_statistics_pvariance(data):
    m = sum(data) * 1.0 / (len(data) * 1.0)
    return sum([(x - m) ** 2 for x in data]) / (len(data) * 1.0)

def __pl_statistics_variance(data):
    if len(data) < 2:
        raise StatisticsError("variance requires at least two data points")
    m = sum(data) * 1.0 / (len(data) * 1.0)
    return sum([(x - m) ** 2 for x in data]) / (len(data) * 1.0 - 1.0)

def __pl_statistics_stdev(data):
    return sqrt(__pl_statistics_variance(data))

def __pl_statistics_pstdev(data):
    return sqrt(__pl_statistics_pvariance(data))

#: math
def __pl_math_isclose(a, b, rel_tol=0.000000001, abs_tol=0.0):
    if a == b:
        return True
    return abs(a - b) <= max(rel_tol * max(abs(a), abs(b)), abs_tol)

def __pl_math_factorial(n):
    if n < 0:
        raise ValueError("factorial() not defined for negative values")
    out = 1
    for i in range(2, n + 1):
        out = out * i
    return out

def __pl_math_comb(n, k):
    if k > n:
        return 0
    k = min(k, n - k)
    out = 1
    for i in range(1, k + 1):
        out = out * (n - k + i) // i
    return out

def __pl_math_perm(n, k=None):
    m = n if k is None else k
    if m > n:
        return 0
    out = 1
    for i in range(n - m + 1, n + 1):
        out = out * i
    return out

def __pl_math_prod(iterable, start=1):
    out = start
    for x in iterable:
        out = out * x
    return out

def __pl_math_trunc(x):
    return int(x)

def __pl_math_isqrt(n):
    if n < 0:
        raise ValueError("isqrt() argument must be nonnegative")
    if n >= 4503599627370496:
        x = 2 * int(sqrt(n)) + 1
        while True:
            y = (x + n // x) // 2
            if y >= x:
                return x
            x = y
    r = int(sqrt(n))
    while r * r > n:
        r -= 1
    while (r + 1) * (r + 1) <= n:
        r += 1
    return r

def __pl_math_isnan(x):
    return x != x

def __pl_math_isinf(x):
    return x == __py_lib("inf", []) or x == -__py_lib("inf", [])

def __pl_math_isfinite(x):
    return not (x != x or __pl_math_isinf(x))

def __pl_math_degrees(x):
    return x * 57.29577951308232

def __pl_math_radians(x):
    return x * 0.017453292519943295

def __pl_math_lcm(a, b):
    return lcm(a, b)

def __pl_math_dist(p, q):
    return sqrt(sum([(p[i] - q[i]) ** 2 for i in range(len(p))]) * 1.0)

def __pl_math_copysign(x, y):
    if y < 0:
        return -abs(x) * 1.0
    return abs(x) * 1.0

def __plc_math_nan():
    return __py_lib("nan", [])

#: enum
class __pl_enum_Member:
    def __init__(self, kind, name, value):
        self.kind = kind
        self.name = name
        self.value = value
    def __str__(self):
        return self.kind + "." + self.name
    def __repr__(self):
        shown = str(self.value)
        if type(self.value) == "String":
            shown = "'" + self.value + "'"
        return "<" + self.kind + "." + self.name + ": " + shown + ">"

def __pl_enum_of(members, value):
    for m in members:
        if m.value == value:
            return m
    raise ValueError(str(value) + " is not a valid " + members[0].kind)

def __pl_enum_named(members, name):
    for m in members:
        if m.name == name:
            return m
    raise KeyError(name)

#: copy
def __pl_copy_copy(x):
    return __py_lib("copy", [x])

def __pl_copy_deepcopy(x):
    return __py_lib("deepcopy", [x])

#: io
def __pl_io_StringIO(initial_value=""):
    return __py_keepends(initial_value)

#: operator
def __pl_operator_itemgetter(*items):
    if len(items) == 1:
        k = items[0]
        return lambda r: r[k]
    return lambda r: [r[i] for i in items]

def __pl_operator_add(a, b):
    return a + b

def __pl_operator_sub(a, b):
    return a - b

def __pl_operator_mul(a, b):
    return a * b

def __pl_operator_eq(a, b):
    return a == b

def __pl_operator_lt(a, b):
    return a < b

def __pl_operator_gt(a, b):
    return a > b

def __pl_operator_neg(a):
    return -a

def __pl_functools_partial(func, *args):
    return lambda *more: func(*args, *more)

#: logging
def __plc_logging_DEBUG():
    return 10

def __plc_logging_INFO():
    return 20

def __plc_logging_WARNING():
    return 30

def __plc_logging_ERROR():
    return 40

def __plc_logging_CRITICAL():
    return 50

def __pl_logging_number(level):
    names = {"DEBUG": 10, "INFO": 20, "WARNING": 30, "WARN": 30, "ERROR": 40, "CRITICAL": 50, "FATAL": 50}
    if level in names:
        return names[level]
    return level

def __pl_logging_set(field, value):
    __py_lib("keep", ["#logging." + field, {"value": value}])

def __pl_logging_get(field, default):
    key = "#logging." + field
    v = __py_lib("kept_or", [key, "value"])
    if v == key:
        return default
    return v

def __pl_logging_basicConfig(level=None, format=None, datefmt=None, stream=None, filename=None, filemode="a", handlers=None, force=False, style="%", encoding=None):
    if level is not None:
        __pl_logging_set("level", __pl_logging_number(level))
    if format is not None:
        __pl_logging_set("format", format)
    if datefmt is not None:
        __pl_logging_set("datefmt", datefmt)
    if stream is not None:
        __pl_logging_set("stream", stream)
    if filename is not None:
        if filemode == "w":
            __py_sys("write", [str(filename), ""])
        __pl_logging_set("file", str(filename))

def __pl_logging_line(name, word, message):
    form = __pl_logging_get("format", "%(levelname)s:%(name)s:%(message)s")
    out = ""
    i = 0
    while i < len(form):
        if form[i:i + 2] != "%(":
            out = out + form[i]
            i += 1
            continue
        end = form.find(")", i)
        field = form[i + 2:end]
        j = end + 1
        while j < len(form) and not form[j].isalpha():
            j += 1
        spec = form[end + 1:j + 1]
        value = ""
        if field == "message":
            value = message
        elif field == "levelname":
            value = word
        elif field == "name":
            value = name
        elif field == "asctime":
            shape = __pl_logging_get("datefmt", "")
            now = __pl_datetime_datetime_now()
            if shape == "":
                value = __pl_dt_strftime(now, "%Y-%m-%d %H:%M:%S") + ",000"
            else:
                value = __pl_dt_strftime(now, shape)
        else:
            raise ValueError("logging: the field %(" + field + ")s of a format is not known here: asctime, levelname, name and message are")
        out = out + __py_lib("percent", ["%" + spec, tuple([value])])
        i = j + 1
    return out

def __pl_logging_write(name, own, level, word, msg, args):
    least = own
    if least == 0:
        least = __pl_logging_get("level", 30)
    if level < least:
        return
    message = str(msg)
    if len(args) > 0:
        message = __py_lib("percent", [message, tuple(args)])
    line = __pl_logging_line(name, word, message)
    path = __pl_logging_get("file", "")
    if path != "":
        with open(path, "a") as f:
            f.write(line + "\n")
    elif __pl_logging_get("stream", 2) == 1:
        print(line)
    else:
        __py_err(line + "\n")

def __pl_logging_debug(msg, *args, exc_info=None, extra=None):
    __pl_logging_write("root", 0, 10, "DEBUG", msg, args)

def __pl_logging_info(msg, *args, exc_info=None, extra=None):
    __pl_logging_write("root", 0, 20, "INFO", msg, args)

def __pl_logging_warning(msg, *args, exc_info=None, extra=None):
    __pl_logging_write("root", 0, 30, "WARNING", msg, args)

def __pl_logging_error(msg, *args, exc_info=None, extra=None):
    __pl_logging_write("root", 0, 40, "ERROR", msg, args)

def __pl_logging_exception(msg, *args):
    __pl_logging_write("root", 0, 40, "ERROR", msg, args)

def __pl_logging_critical(msg, *args, exc_info=None, extra=None):
    __pl_logging_write("root", 0, 50, "CRITICAL", msg, args)

def __pl_logging_getLogger(name=None):
    if name is None:
        return __pl_logging_Logger("root")
    return __pl_logging_Logger(name)

class __pl_logging_Logger:
    def __init__(self, name):
        self.name = name
        self.level = 0
    def setLevel(self, level):
        self.level = __pl_logging_number(level)
        if self.name == "root":
            __pl_logging_set("level", self.level)
    def debug(self, msg, *args, exc_info=None, extra=None):
        __pl_logging_write(self.name, self.level, 10, "DEBUG", msg, args)
    def info(self, msg, *args, exc_info=None, extra=None):
        __pl_logging_write(self.name, self.level, 20, "INFO", msg, args)
    def warning(self, msg, *args, exc_info=None, extra=None):
        __pl_logging_write(self.name, self.level, 30, "WARNING", msg, args)
    def error(self, msg, *args, exc_info=None, extra=None):
        __pl_logging_write(self.name, self.level, 40, "ERROR", msg, args)
    def exception(self, msg, *args):
        __pl_logging_write(self.name, self.level, 40, "ERROR", msg, args)
    def critical(self, msg, *args, exc_info=None, extra=None):
        __pl_logging_write(self.name, self.level, 50, "CRITICAL", msg, args)

#: decimal
def __plc_decimal_ROUND_HALF_EVEN():
    return "ROUND_HALF_EVEN"

def __plc_decimal_ROUND_HALF_UP():
    return "ROUND_HALF_UP"

def __plc_decimal_ROUND_HALF_DOWN():
    return "ROUND_HALF_DOWN"

def __plc_decimal_ROUND_UP():
    return "ROUND_UP"

def __plc_decimal_ROUND_DOWN():
    return "ROUND_DOWN"

def __plc_decimal_ROUND_CEILING():
    return "ROUND_CEILING"

def __plc_decimal_ROUND_FLOOR():
    return "ROUND_FLOOR"

def __plc_decimal_ROUND_05UP():
    return "ROUND_05UP"

class __pl_decimal_Context:
    def __init__(self, prec=28, rounding="ROUND_HALF_EVEN"):
        self.prec = prec
        self.rounding = rounding

def __pl_decimal_getcontext():
    c = __py_lib("kept_or", ["#decimal", "value"])
    if type(c) == "String":
        c = __pl_decimal_Context(28, "ROUND_HALF_EVEN")
        __py_lib("keep", ["#decimal", {"value": c}])
    return c

def __pl_decimal_setcontext(c):
    __py_lib("keep", ["#decimal", {"value": c}])

class __pl_decimal_localcontext:
    def __init__(self, ctx=None, prec=None, rounding=None):
        self.before = __pl_decimal_getcontext()
        base = ctx if ctx is not None else self.before
        self.inside = __pl_decimal_Context(base.prec if prec is None else prec, base.rounding if rounding is None else rounding)
    def __enter__(self):
        __pl_decimal_setcontext(self.inside)
        return self.inside
    def __exit__(self, kind, value, trace):
        __pl_decimal_setcontext(self.before)

def __pl_decimal_wrong(what):
    raise InvalidOperation("[<class 'decimal." + what + "'>]")

def __pl_decimal_rounded(n, unit, mode):
    a = abs(n)
    q = a // unit
    r = a - q * unit
    if r != 0:
        if mode == "ROUND_HALF_EVEN":
            up = 2 * r > unit or (2 * r == unit and q % 2 == 1)
        elif mode == "ROUND_HALF_UP":
            up = 2 * r >= unit
        elif mode == "ROUND_HALF_DOWN":
            up = 2 * r > unit
        elif mode == "ROUND_DOWN":
            up = False
        elif mode == "ROUND_UP":
            up = True
        elif mode == "ROUND_CEILING":
            up = n > 0
        elif mode == "ROUND_FLOOR":
            up = n < 0
        elif mode == "ROUND_05UP":
            up = q % 5 == 0
        else:
            raise TypeError("valid values for rounding are:\n  [ROUND_CEILING, ROUND_FLOOR, ROUND_UP, ROUND_DOWN,\n   ROUND_HALF_UP, ROUND_HALF_DOWN, ROUND_HALF_EVEN,\n   ROUND_05UP]")
        if up:
            q += 1
    if n < 0:
        return -q
    return q

def __pl_decimal_fit(n, e, minus=False):
    c = __pl_decimal_getcontext()
    if abs(n) >= 10 ** c.prec:
        over = len(str(abs(n))) - c.prec
        n = __pl_decimal_rounded(n, 10 ** over, c.rounding)
        e += over
        if abs(n) == 10 ** c.prec:
            n = n // 10
            e += 1
    return __pl_decimal_make(n, e, minus)

def __pl_decimal_make(n, e, minus=False):
    d = __pl_decimal_Decimal(0)
    d.n = n
    d.e = e
    d.minus = n < 0 or (n == 0 and minus)
    while n % 10 == 0 and n != 0:
        n = n // 10
        e += 1
    d.kn = n
    d.ke = e if n != 0 else 0
    return d

def __pl_decimal_digits(s):
    if s == "":
        return True
    for c in s:
        if c not in "0123456789":
            return False
    return True

def __pl_decimal_read(text):
    s = text.strip().replace("_", "")
    sign = 1
    if s[:1] == "-" or s[:1] == "+":
        if s[0] == "-":
            sign = -1
        s = s[1:]
    low = s.lower()
    if low == "nan" or low == "snan" or low == "inf" or low == "infinity":
        raise NotImplementedError("Ahsare's Decimal has no NaN and no Infinity")
    e = 0
    at = low.find("e")
    if at >= 0:
        power = s[at + 1:]
        digits = power[1:] if power[:1] == "-" or power[:1] == "+" else power
        if digits == "" or not __pl_decimal_digits(digits):
            __pl_decimal_wrong("ConversionSyntax")
        e = int(power)
        s = s[:at]
    whole = s
    part = ""
    dot = s.find(".")
    if dot >= 0:
        whole = s[:dot]
        part = s[dot + 1:]
    if whole + part == "" or not __pl_decimal_digits(whole) or not __pl_decimal_digits(part):
        __pl_decimal_wrong("ConversionSyntax")
    return [sign * int(whole + part), e - len(part), sign < 0]

def __pl_decimal_from_float(x):
    if x != x or x - x != 0.0:
        raise NotImplementedError("Ahsare's Decimal has no NaN and no Infinity")
    minus = str(x)[0] == "-"
    k = 0
    while x != int(x):
        x = x * 2.0
        k += 1
    return [int(x) * 5 ** k, -k, minus]

def __pl_decimal_Decimal_from_float(x):
    return __pl_decimal_Decimal(x)

def __pl_decimal_other(o, sign, turned=False):
    if isinstance(o, __pl_decimal_Decimal):
        return o
    if type(o) == "Int" or type(o) == "Bool":
        return __pl_decimal_make(int(o), 0)
    kind = __py_what(o)
    if sign in "< <= > >=":
        raise TypeError("'" + sign + "' not supported between instances of 'decimal.Decimal' and '" + kind + "'")
    if turned:
        raise TypeError("unsupported operand type(s) for " + sign + ": '" + kind + "' and 'decimal.Decimal'")
    raise TypeError("unsupported operand type(s) for " + sign + ": 'decimal.Decimal' and '" + kind + "'")

def __pl_decimal_order(a, o, sign):
    if type(o) == "Float":
        o = __pl_decimal_Decimal(o)
    b = __pl_decimal_other(o, sign)
    if a.e == b.e:
        return a.n - b.n
    if a.e > b.e:
        return a.n * 10 ** (a.e - b.e) - b.n
    return a.n - b.n * 10 ** (b.e - a.e)

def __pl_decimal_plus(a, b, s):
    if a.e == b.e:
        n = a.n + s * b.n
        e = a.e
    elif a.e > b.e:
        n = a.n * 10 ** (a.e - b.e) + s * b.n
        e = b.e
    else:
        n = a.n + s * b.n * 10 ** (b.e - a.e)
        e = a.e
    if n != 0:
        return __pl_decimal_fit(n, e)
    # The sign of a sum that is zero.
    other = b.minus if s > 0 else not b.minus
    if a.minus == other:
        return __pl_decimal_make(0, e, a.minus)
    return __pl_decimal_make(0, e, __pl_decimal_getcontext().rounding == "ROUND_FLOOR")

def __pl_decimal_over(a, b):
    if b.n == 0:
        if a.n == 0:
            __pl_decimal_wrong("DivisionUndefined")
        raise DivisionByZero("[<class 'decimal.DivisionByZero'>]")
    ideal = a.e - b.e
    if a.n == 0:
        return __pl_decimal_make(0, ideal, a.minus != b.minus)
    shift = len(str(abs(b.n))) - len(str(abs(a.n))) + __pl_decimal_getcontext().prec + 1
    x = abs(a.n)
    y = abs(b.n)
    if shift >= 0:
        x = x * 10 ** shift
    else:
        y = y * 10 ** (-shift)
    q = x // y
    e = ideal - shift
    if q * y != x:
        if q % 5 == 0:
            q += 1
    else:
        while e < ideal and q % 10 == 0:
            q = q // 10
            e += 1
    if a.minus != b.minus:
        q = -q
    return __pl_decimal_fit(q, e)

def __pl_decimal_parts(a, b, sign):
    if b.n == 0:
        if a.n == 0 and sign == "//":
            __pl_decimal_wrong("DivisionUndefined")
        if sign == "%":
            __pl_decimal_wrong("DivisionUndefined" if a.n == 0 else "InvalidOperation")
        raise DivisionByZero("[<class 'decimal.DivisionByZero'>]")
    e = min(a.e, b.e)
    x = abs(a.n) * 10 ** (a.e - e)
    y = abs(b.n) * 10 ** (b.e - e)
    q = x // y
    if q >= 10 ** __pl_decimal_getcontext().prec:
        __pl_decimal_wrong("DivisionImpossible")
    return [q, x - q * y, e]

def __pl_decimal_floor(a, b):
    q = __pl_decimal_parts(a, b, "//")[0]
    minus = a.minus != b.minus
    return __pl_decimal_make(-q if minus else q, 0, minus)

def __pl_decimal_rest(a, b):
    r = __pl_decimal_parts(a, b, "%")
    return __pl_decimal_fit(-r[1] if a.minus else r[1], r[2], a.minus)

def __pl_decimal_power(a, b):
    if b.kn != 0 and b.ke < 0:
        if b.kn == 5 and b.ke == -1:
            return a.sqrt()
        raise NotImplementedError("Ahsare's Decimal is raised to whole powers only")
    k = b.kn * 10 ** b.ke
    if k == 0 and a.n == 0:
        __pl_decimal_wrong("InvalidOperation")
    minus = a.minus and k % 2 == 1
    if a.n == 0 and k > 0:
        return __pl_decimal_make(0, 0, minus)
    if k >= 0:
        return __pl_decimal_fit(a.n ** k, a.e * k, minus)
    if a.n == 0:
        raise NotImplementedError("Ahsare's Decimal has no NaN and no Infinity")
    return __pl_decimal_over(__pl_decimal_make(1, 0), __pl_decimal_make(a.n ** (-k), a.e * (-k), minus))

def __pl_decimal_root(n):
    if n < 2:
        return n
    x = 10 ** ((len(str(n)) + 1) // 2)
    while True:
        y = (x + n // x) // 2
        if y >= x:
            return x
        x = y

def __pl_decimal_group(whole, mark, least):
    while True:
        if mark == "":
            return whole.zfill(least)
        out = ""
        rest = whole
        while len(rest) > 3:
            out = mark + rest[len(rest) - 3:] + out
            rest = rest[:len(rest) - 3]
        out = rest + out
        if len(out) >= least:
            return out
        whole = "0" + whole

def __pl_decimal_shown(d, spec):
    i = 0
    fill = " "
    align = ">"
    if len(spec) > 1 and spec[1] in "<>^=":
        fill = spec[0]
        align = spec[1]
        i = 2
    elif spec[:1] != "" and spec[0] in "<>^=":
        align = spec[0]
        i = 1
    plus = ""
    if spec[i:i + 1] != "" and spec[i] in "+- ":
        plus = "" if spec[i] == "-" else spec[i]
        i += 1
    if spec[i:i + 1] == "0":
        if align == ">" and i == 0 or i == 1 and plus != "":
            fill = "0"
            align = "="
        i += 1
    width = 0
    while spec[i:i + 1].isdigit():
        width = width * 10 + int(spec[i])
        i += 1
    mark = ""
    if spec[i:i + 1] == "," or spec[i:i + 1] == "_":
        mark = spec[i]
        i += 1
    places = -1
    if spec[i:i + 1] == ".":
        i += 1
        places = 0
        while spec[i:i + 1].isdigit():
            places = places * 10 + int(spec[i])
            i += 1
    kind = spec[i:]
    if kind == "":
        kind = "G"
    if len(kind) != 1 or kind not in "eEfFgG%":
        raise ValueError("invalid format string")
    n = abs(d.n)
    e = d.e
    mode = __pl_decimal_getcontext().rounding
    negative = d.minus
    if kind == "%":
        e += 2
    keep = -1
    if places >= 0:
        if kind in "fF%":
            if e < -places:
                n = abs(__pl_decimal_rounded(d.n, 10 ** (-places - e), mode))
            else:
                n = n * 10 ** (e + places)
            e = -places
        elif kind in "eE":
            keep = places + 1
        elif places == 0:
            keep = 1
        else:
            keep = places
    elif kind in "fF%" and n == 0 and e > 0:
        e = 0
    digits = str(n)
    if keep > 0 and (len(digits) > keep or kind in "eE"):
        if len(digits) > keep:
            over = len(digits) - keep
            n = abs(__pl_decimal_rounded(d.n, 10 ** over, mode))
            e += over
            if len(str(n)) > keep:
                n = n // 10
                e += 1
        elif n != 0:
            e -= keep - len(digits)
            n = n * 10 ** (keep - len(digits))
        digits = str(n)
    left = e + len(digits)
    if kind in "eE":
        dot = 1 - places if n == 0 and places >= 0 else 1
    elif kind in "fF%":
        dot = left
    elif e <= 0 and left > -6:
        dot = left
    else:
        dot = 1
    if dot < 0:
        whole = "0"
        part = "0" * (-dot) + digits
    elif dot > len(digits):
        whole = digits + "0" * (dot - len(digits))
        part = ""
    else:
        whole = digits[:dot]
        if whole == "":
            whole = "0"
        part = digits[dot:]
    tail = ""
    if part != "":
        tail = "." + part
    power = left - dot
    if power != 0 or kind in "eE":
        tail = tail + ("E" if kind in "EG" else "e") + ("+" if power >= 0 else "") + str(power)
    if kind == "%":
        tail = tail + "%"
    sign = "-" if negative else plus
    least = width - len(tail) - len(sign) if fill == "0" and align == "=" else 0
    body = __pl_decimal_group(whole, mark, least) + tail
    room = width - len(sign) - len(body)
    if room < 0:
        room = 0
    if align == "<":
        return sign + body + fill * room
    if align == "=":
        return sign + fill * room + body
    if align == "^":
        half = room // 2
        return fill * half + sign + body + fill * (room - half)
    return fill * room + sign + body

class __pl_decimal_DecimalTuple:
    def __init__(self, sign, digits, exponent):
        self.sign = sign
        self.digits = digits
        self.exponent = exponent
    def __repr__(self):
        return "DecimalTuple(sign=" + str(self.sign) + ", digits=" + str(self.digits) + ", exponent=" + str(self.exponent) + ")"

class __pl_decimal_Decimal:
    def __init__(self, value=0):
        got = [0, 0, False]
        if type(value) == "Int" or type(value) == "Bool":
            got = [int(value), 0, False]
        elif type(value) == "String":
            got = __pl_decimal_read(value)
        elif type(value) == "Float":
            got = __pl_decimal_from_float(value)
        elif isinstance(value, __pl_decimal_Decimal):
            got = [value.n, value.e, value.minus]
        else:
            raise TypeError("conversion from " + __py_what(value) + " to Decimal is not supported")
        n = got[0]
        e = got[1]
        self.n = n
        self.e = e
        self.minus = n < 0 or got[2]
        while n % 10 == 0 and n != 0:
            n = n // 10
            e += 1
        self.kn = n
        self.ke = e if n != 0 else 0
    def __str__(self):
        digits = str(abs(self.n))
        left = self.e + len(digits)
        dot = left if self.e <= 0 and left > -6 else 1
        if dot <= 0:
            out = "0." + "0" * (-dot) + digits
        elif dot >= len(digits):
            out = digits + "0" * (dot - len(digits))
        else:
            out = digits[:dot] + "." + digits[dot:]
        if left != dot:
            out = out + "E" + ("+" if left > dot else "") + str(left - dot)
        return "-" + out if self.minus else out
    def __repr__(self):
        return "Decimal('" + str(self) + "')"
    def __format__(self, spec):
        if spec == "":
            return str(self)
        return __pl_decimal_shown(self, spec)
    def __add__(self, o):
        return __pl_decimal_plus(self, __pl_decimal_other(o, "+"), 1)
    def __radd__(self, o):
        return __pl_decimal_plus(__pl_decimal_other(o, "+", True), self, 1)
    def __sub__(self, o):
        return __pl_decimal_plus(self, __pl_decimal_other(o, "-"), -1)
    def __rsub__(self, o):
        return __pl_decimal_plus(__pl_decimal_other(o, "-", True), self, -1)
    def __mul__(self, o):
        b = __pl_decimal_other(o, "*")
        return __pl_decimal_fit(self.n * b.n, self.e + b.e, self.minus != b.minus)
    def __rmul__(self, o):
        b = __pl_decimal_other(o, "*", True)
        return __pl_decimal_fit(self.n * b.n, self.e + b.e, self.minus != b.minus)
    def __truediv__(self, o):
        return __pl_decimal_over(self, __pl_decimal_other(o, "/"))
    def __rtruediv__(self, o):
        return __pl_decimal_over(__pl_decimal_other(o, "/", True), self)
    def __floordiv__(self, o):
        return __pl_decimal_floor(self, __pl_decimal_other(o, "//"))
    def __rfloordiv__(self, o):
        return __pl_decimal_floor(__pl_decimal_other(o, "//", True), self)
    def __mod__(self, o):
        return __pl_decimal_rest(self, __pl_decimal_other(o, "%"))
    def __rmod__(self, o):
        return __pl_decimal_rest(__pl_decimal_other(o, "%", True), self)
    def __pow__(self, o):
        return __pl_decimal_power(self, __pl_decimal_other(o, "** or pow()"))
    def __rpow__(self, o):
        return __pl_decimal_power(__pl_decimal_other(o, "** or pow()", True), self)
    def __neg__(self):
        return __pl_decimal_fit(-self.n, self.e, self.n == 0 and not self.minus and __pl_decimal_getcontext().rounding == "ROUND_FLOOR")
    def __pos__(self):
        return __pl_decimal_fit(self.n, self.e, self.minus and __pl_decimal_getcontext().rounding == "ROUND_FLOOR")
    def __abs__(self):
        return __pl_decimal_fit(abs(self.n), self.e)
    def __bool__(self):
        return self.n != 0
    def __int__(self):
        if self.e >= 0:
            return self.n * 10 ** self.e
        q = abs(self.n) // 10 ** (-self.e)
        return -q if self.n < 0 else q
    def __float__(self):
        return float(str(self))
    def __round__(self, places=None):
        if places is None:
            if self.e >= 0:
                return self.n * 10 ** self.e
            return __pl_decimal_rounded(self.n, 10 ** (-self.e), "ROUND_HALF_EVEN")
        return self.quantize(__pl_decimal_make(1, -places))
    def __eq__(self, o):
        if type(o) == "Int" or type(o) == "Float" or type(o) == "Bool" or isinstance(o, __pl_decimal_Decimal):
            return __pl_decimal_order(self, o, "==") == 0
        return False
    def __lt__(self, o):
        return __pl_decimal_order(self, o, "<") < 0
    def __le__(self, o):
        return __pl_decimal_order(self, o, "<=") <= 0
    def __gt__(self, o):
        return __pl_decimal_order(self, o, ">") > 0
    def __ge__(self, o):
        return __pl_decimal_order(self, o, ">=") >= 0
    def __hash__(self):
        return hash((self.kn, self.ke))
    def quantize(self, exp, rounding=None):
        c = __pl_decimal_getcontext()
        to = __pl_decimal_other(exp, "quantize").e
        if self.e >= to:
            n = self.n * 10 ** (self.e - to)
        else:
            n = __pl_decimal_rounded(self.n, 10 ** (to - self.e), c.rounding if rounding is None else rounding)
        if abs(n) >= 10 ** c.prec:
            __pl_decimal_wrong("InvalidOperation")
        return __pl_decimal_make(n, to, self.minus)
    def to_integral_value(self, rounding=None):
        if self.e >= 0:
            return self
        mode = __pl_decimal_getcontext().rounding if rounding is None else rounding
        return __pl_decimal_make(__pl_decimal_rounded(self.n, 10 ** (-self.e), mode), 0, self.minus)
    def to_integral(self, rounding=None):
        return self.to_integral_value(rounding)
    def to_integral_exact(self, rounding=None):
        return self.to_integral_value(rounding)
    def normalize(self):
        d = __pl_decimal_fit(self.n, self.e, self.minus)
        return __pl_decimal_make(d.kn, d.ke, d.minus)
    def sqrt(self):
        if self.n < 0:
            __pl_decimal_wrong("InvalidOperation")
        if self.n == 0:
            return __pl_decimal_make(0, self.e // 2, self.minus)
        digits = len(str(self.n))
        e = self.e // 2
        c = self.n
        if self.e % 2 == 1:
            c = c * 10
            size = digits // 2 + 1
        else:
            size = (digits + 1) // 2
        shift = __pl_decimal_getcontext().prec + 1 - size
        exact = True
        if shift >= 0:
            c = c * 100 ** shift
        else:
            unit = 100 ** (-shift)
            exact = c % unit == 0
            c = c // unit
        e -= shift
        n = __pl_decimal_root(c)
        if exact and n * n == c:
            n = n // 10 ** shift if shift >= 0 else n * 10 ** (-shift)
            e += shift
        elif n % 5 == 0:
            n += 1
        with __pl_decimal_localcontext(None, None, "ROUND_HALF_EVEN"):
            return __pl_decimal_fit(n, e)
    def as_tuple(self):
        return __pl_decimal_DecimalTuple(1 if self.minus else 0, tuple([int(c) for c in str(abs(self.n))]), self.e)
    def adjusted(self):
        return self.e + len(str(abs(self.n))) - 1 if self.n != 0 else self.e
    def compare(self, o):
        way = __pl_decimal_order(self, o, "compare")
        return __pl_decimal_make(1 if way > 0 else -1 if way < 0 else 0, 0)
    def copy_abs(self):
        return __pl_decimal_make(abs(self.n), self.e)
    def copy_negate(self):
        return __pl_decimal_make(-self.n, self.e, not self.minus)
    def scaleb(self, k):
        return __pl_decimal_fit(self.n, self.e + int(k), self.minus)
    def is_zero(self):
        return self.n == 0
    def is_signed(self):
        return self.minus
    def is_nan(self):
        return False
    def is_finite(self):
        return True
    def is_infinite(self):
        return False

#: collections
def __pl_collections_OrderedDict(pairs=None):
    if pairs is None:
        return {}
    return dict(pairs)

#: ahsare
class __pl_ahsare_transaction:
    def __init__(self):
        self.mark = None
    def __enter__(self):
        self.mark = __py_sys("mark", [])
        return self
    def __exit__(self, kind, value, trace):
        if kind is None:
            __py_sys("release", [self.mark])
        else:
            __py_sys("rollback", [self.mark])
