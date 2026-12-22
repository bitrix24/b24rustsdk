"""Offline tests for the evidence used by the file acceptance scenario."""
from io import BytesIO
from pathlib import Path
from unittest import TestCase, main
from zipfile import ZIP_DEFLATED, ZipFile

from check_docx import check

SOURCE = Path("target/b24-sdk-fixture.docx")


def repack(change=False):
    buf = BytesIO()
    with ZipFile(SOURCE) as source, ZipFile(buf, "w", ZIP_DEFLATED) as copy:
        for name in source.namelist():
            data = source.read(name)
            if change:
                data = data.replace(b"{DocumentNumber}", b"{Different}")
            copy.writestr(name, data)
    return buf


class DocxTest(TestCase):
    def test_accept_repacked_docx(self):
        self.assertTrue(check(SOURCE, repack()))

    def test_reject_changed_placeholder(self):
        self.assertFalse(check(SOURCE, repack(change=True)))

    def test_reject_missing_document(self):
        buf = BytesIO()
        with ZipFile(buf, "w") as copy:
            copy.writestr("word/extra.xml", b"<extra/>")
        with self.assertRaises(ValueError):
            check(SOURCE, buf)


if __name__ == "__main__":
    main()
