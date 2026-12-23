"""Copies text on any key press, then freezes as soon as another app asks for it."""
import os
import signal

from PyQt6.QtCore import QMimeData
from PyQt6.QtWidgets import QApplication, QWidget

app = QApplication([])


class Text(QMimeData):
    def formats(self):
        return ["text/plain;charset=utf-8"]

    def hasFormat(self, mime):
        return mime in self.formats()

    def retrieveData(self, mime, kind):
        window.hide()
        for _ in range(20):
            app.processEvents()
        os.kill(os.getpid(), signal.SIGSTOP)


class Window(QWidget):
    def keyPressEvent(self, event):
        app.clipboard().setMimeData(text)


text = Text()
window = Window()
window.show()
app.exec()
