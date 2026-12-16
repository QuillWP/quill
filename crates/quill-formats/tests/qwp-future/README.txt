Files from a future Quill: comments.qwp from qwp-baseline with the format
version in document.bin raised, and one field Quill does not know (tag
9000) added. They were made with Python's zipfile and are never
regenerated or edited. tests/qwp_future.rs checks what Quill does with
each, as docs/qwp-compatibility.md promises:

newer-minor.qwp       format 1.65535: opens, with the newer-version
                      warning, everything it knows read as before
newer-major.qwp       format 2.0: refused
highest-version.qwp   format 65535.65535: refused
