import os, sys
sys.path.insert(0, os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
from fcbuild import *

def build():
    return frame("Part/example", 0, 0, 200, 60, fill=BLACK, radius=14, children=[
        text("15:48", 20, 18, 16, WHITE, 600), rect("bar", 100, 26, 60, 6, DIM, 3), ellipse("dot", 170, 24, 10, 10, GREEN)])

if __name__ == "__main__":
    check(build(), out="example.png")
