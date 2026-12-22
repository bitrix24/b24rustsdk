"""Check a returned DOCX without extracting any portal files to disk."""
from io import BytesIO
from pathlib import Path
import sys
from xml.etree import ElementTree
from zipfile import ZipFile

WORD = "{http://schemas.openxmlformats.org/wordprocessingml/2006/main}"


def content(doc):
    names = doc.namelist()
    parts = ("[Content_Types].xml", "_rels/.rels", "word/document.xml")
    if any(names.count(name) != 1 for name in parts):
        raise ValueError
    if sum(entry.file_size for entry in doc.infolist()) > 512 * 1024:
        raise ValueError
    document = doc.read(parts[-1])
    if b"<!DOCTYPE" in document or b"<!ENTITY" in document:
        raise ValueError
    root = ElementTree.fromstring(document)
    if root.tag != WORD + "document":
        raise ValueError
    return [p.text for p in root.iter(WORD + "t")]


def check(source, downloaded):
    with ZipFile(source) as expected, ZipFile(downloaded) as actual:
        text = content(actual)
        if not text or text != content(expected):
            return False
        if sorted(expected.namelist()) == sorted(actual.namelist()) and all(
            expected.read(n) == actual.read(n) for n in expected.namelist()
        ):
            print("DOCX: all uncompressed parts matched")
        else:
            print("DOCX: document text and placeholder matched, package differs")
        return True


if __name__ == "__main__":
    try:
        ok = check(Path("target/b24-sdk-fixture.docx"), BytesIO(sys.stdin.buffer.read(65537)))
    except Exception:
        # Do not print file contents, server errors or filenames.
        ok = False
    sys.exit(0 if ok else 1)
