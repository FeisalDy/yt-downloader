"""Copies the text in the first argument and hands it out until stopped. With "frozen" after it,
never hands it out. With "later", waits for a line of input before copying."""
import os
import signal
import sys

from PyQt6.QtWidgets import QApplication

app = QApplication([])
if sys.argv[2:] == ["later"]:
    print("ready", flush=True)
    sys.stdin.readline()
app.clipboard().setText(sys.argv[1])
assert app.clipboard().ownsClipboard()
print("copied", flush=True)
if sys.argv[2:] == ["frozen"]:
    os.kill(os.getpid(), signal.SIGSTOP)
app.exec()
