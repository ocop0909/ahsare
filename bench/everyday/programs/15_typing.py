from __future__ import annotations
from dataclasses import dataclass, field
from typing import Optional
from enum import Enum
class Color(Enum):
    RED = 1
    BLUE = 2
@dataclass
class T:
    name: str
    tags: list[str] = field(default_factory=list)
    parent: Optional[str] = None
t = T("a"); t.tags.append("z")
print(t, Color.RED, Color.BLUE.value, Color["RED"].name)
