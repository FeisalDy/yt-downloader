"""Stands in for the desktop's folder dialog: answers with what the arguments say, as soon as it is asked."""
import sys

from PyQt6.QtCore import QCoreApplication, QMetaType, QObject, QTimer, pyqtClassInfo, pyqtSlot
from PyQt6.QtDBus import QDBusArgument, QDBusConnection, QDBusMessage, QDBusObjectPath

outcome, folder = int(sys.argv[1]), sys.argv[2]
app = QCoreApplication([])
bus = QDBusConnection.sessionBus()


@pyqtClassInfo("D-Bus Interface", "org.freedesktop.portal.FileChooser")
class FileChooser(QObject):
    @pyqtSlot(str, str, "QVariantMap", QDBusMessage, result=QDBusObjectPath)
    def OpenFile(self, parent, title, options, message):
        print(title, options["directory"], bytes(options["current_folder"]), flush=True)
        sender = message.service().removeprefix(":").replace(".", "_")
        request = f"/org/freedesktop/portal/desktop/request/{sender}/{options['handle_token']}"
        number = QDBusArgument()
        number.add(outcome, QMetaType.Type.UInt.value)
        answer = QDBusMessage.createSignal(request, "org.freedesktop.portal.Request", "Response")
        answer.setArguments([number, {"uris": [folder]} if outcome == 0 else {}])
        QTimer.singleShot(100, lambda: bus.send(answer))
        return QDBusObjectPath(request)


chooser = FileChooser()
assert bus.registerObject("/org/freedesktop/portal/desktop", chooser, QDBusConnection.RegisterOption.ExportAllSlots)
assert bus.registerService("org.freedesktop.portal.Desktop")
print("ready", flush=True)
app.exec()
