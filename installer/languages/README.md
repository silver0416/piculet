# Installer language files

`ChineseSimplified.isl` and `ChineseTraditional.isl` are the unofficial translations from the Inno Setup 6.2.2
sources. They are kept here, unmodified, as a fallback: Inno Setup 6 does not install them with the compiler.
Both became official in 7.0.2, and `piculet.iss` uses the compiler's own copies when it has them.

| File | Source | SHA-256 |
|---|---|---|
| `ChineseSimplified.isl` | <https://github.com/jrsoftware/issrc/blob/is-6_2_2/Files/Languages/Unofficial/ChineseSimplified.isl> | `8897d1dc319935d359fc52a27cd18bc7ff4c7b7660c58cb23b3893eb99c9db23` |
| `ChineseTraditional.isl` | <https://github.com/jrsoftware/issrc/blob/is-6_2_2/Files/Languages/Unofficial/ChineseTraditional.isl> | `ab22b0ebf82969d1c9a7208e0e9f60e5119c0c95b9dacc00eb8e5582c7d3c604` |

License: the Inno Setup License, see `INNO-SETUP-LICENSE.txt`. Keep the UTF-8 byte order mark in both files:
Inno Setup 6.2 reads a file without one in the legacy code page.

English and Japanese always come from the installed Inno Setup compiler.
