Vendored mtkclient, and why the patch file exists
=================================================

`vendor/mtkclient` is a clone of https://github.com/bkerler/mtkclient.git pinned at
commit 118a000 (Merge pull request #416). It is tracked as a gitlink, so the repo
records *which* commit it is but not what was changed inside it.

Those changes matter. They are the edits that make mtkclient talk to this handset:
serial and USB enumeration, the DA handler, xflash, the preloader path and Port.py.
Without them the tooling that reads and writes the device does not work.

247 lines across 7 files, uncommitted inside the nested clone. A gitlink does not
carry them, so a fresh clone -- or any cleanup that removes the nested .git -- would
lose them silently.

`mtkclient-local.patch` is `git diff` from inside that clone as of 2026-12-05
(35,858 bytes, sha256 a31a97fa91de6aec...).

Restoring
---------
    git clone https://github.com/bkerler/mtkclient.git vendor/mtkclient
    cd vendor/mtkclient && git checkout 118a000
    git apply ../../tools/vendor-patches/mtkclient-local.patch

Regenerating after more local edits
-----------------------------------
    cd vendor/mtkclient && git diff > ../../tools/vendor-patches/mtkclient-local.patch

The pinned commit is not a submodule: there is no `.gitmodules` entry, so `git
submodule update --init` will not fetch it. Clone it by hand with the commands above.
