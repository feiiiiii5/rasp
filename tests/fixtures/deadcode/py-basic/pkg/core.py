import os
import sys
import json as j
from typing import List


class Used:
    def __init__(self):
        self.value = 1
        self.unused_attr = 2

    def method(self):
        return self.value

    def dead_method(self):
        return 0

    @property
    def dead_prop(self):
        return 1


class DeadClass:
    pass


def run(items: List[int]):
    total = 0
    for item in items:
        total += item
    unused_local = 5
    if False:
        print("never")
    while True:
        break
    return Used().method() + total
    print("after return")


def dead_function(arg):
    return sys.argv


def ignored(x):  # noqa: V103
    return x
