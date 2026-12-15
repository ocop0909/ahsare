# Order of a build

`deps.json` (in the current directory) is an object: each key is a target and its value is the list of targets it depends on (possibly empty). A name that appears only inside a list is a target with no dependencies. Names are strings without spaces. There can be a few thousand targets, and chains of dependencies can be several hundred long.

A target can be built once all of its dependencies are built. Build as follows: at each step, of the targets that can be built now, build the one whose name comes first in ascending order (plain character order). Print one line per built target:

```
<name> <level>
```

where `<level>` is 0 for a target without dependencies and otherwise one more than the highest level among its dependencies.

Targets that can never be built (they are on a dependency cycle, or depend on such a target) are listed at the end on one line, in ascending order: `stuck: <name> <name> ...`. When every target is built, the last line is `stuck: none`. A target that lists itself, or lists the same dependency twice, is possible.

For the file given here the output is:

```
lib 0
app 1
zlib 0
tool 2
stuck: a b c
```
