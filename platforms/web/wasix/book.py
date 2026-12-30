"""Two short chapters for the Reader integration test."""
from io import BytesIO
import sys
from zipfile import ZipFile

data = BytesIO()
with ZipFile(data, "w") as book:
    book.writestr("mimetype", "application/epub+zip")
    book.writestr("META-INF/container.xml", """<container version="1.0" xmlns="urn:oasis:names:tc:opendocument:xmlns:container">
    <rootfiles><rootfile full-path="book.opf" media-type="application/oebps-package+xml"/></rootfiles>
    </container>""")
    book.writestr("book.opf", """<package version="3.0" xmlns="http://www.idpf.org/2007/opf" unique-identifier="book">
    <metadata xmlns:dc="http://purl.org/dc/elements/1.1/">
      <dc:title>Two Chapters</dc:title><dc:identifier id="book">byo-test</dc:identifier><dc:language>en</dc:language>
    </metadata>
    <manifest>
      <item id="nav" href="nav.xhtml" media-type="application/xhtml+xml" properties="nav"/>
      <item id="one" href="one.xhtml" media-type="application/xhtml+xml"/>
      <item id="two" href="two.xhtml" media-type="application/xhtml+xml"/>
    </manifest>
    <spine><itemref idref="one"/><itemref idref="two"/></spine>
    </package>""")
    book.writestr("nav.xhtml", """<html xmlns="http://www.w3.org/1999/xhtml" xmlns:epub="http://www.idpf.org/2007/ops">
    <body><nav epub:type="toc"><ol><li><a href="one.xhtml">One</a></li><li><a href="two.xhtml">Two</a></li></ol></nav></body></html>""")
    for name, text in [("one", "First passage"), ("two", "Second passage")]:
        book.writestr(name + ".xhtml", f'<html xmlns="http://www.w3.org/1999/xhtml"><body><p>{text}</p></body></html>')
sys.stdout.buffer.write(data.getvalue())
