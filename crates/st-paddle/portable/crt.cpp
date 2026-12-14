// 免安裝版（.cargo/portable.toml）才會編進執行檔，見 ../build.rs。
//
// 預先編譯的 ONNX Runtime 以 /MD 編譯，會從 MSVCP140.dll 匯入 C++ 串流類別的成員（__imp_…）。
// 免安裝版改用靜態的 C++ 標準函式庫，裡面沒有這些行內成員的獨立定義；在這裡產生一份，連結器就會把匯入改接到它們。
// 少了任何一個，連結時就會失敗（LNK2001），補在這裡即可。

// 和 /MD 的物件一起連結是刻意的：最後只有一份靜態的 VCRUNTIME 與 C++ 標準函式庫，加上系統的 UCRT。
#define _ALLOW_RUNTIME_LIBRARY_MISMATCH

#include <iostream>
#include <locale>
#include <sstream>

template class std::basic_ios<char>;
template class std::basic_ios<wchar_t>;
template class std::basic_streambuf<char>;
template class std::basic_streambuf<wchar_t>;
template class std::basic_ostream<char>;
template class std::basic_ostream<wchar_t>;
template class std::basic_istream<char>;
template class std::basic_istream<wchar_t>;
template class std::basic_iostream<char>;
template class std::basic_iostream<wchar_t>;
template class std::time_put<char>;
template class std::time_put<wchar_t>;

namespace {

// 不是樣板的成員：取位址才會產生獨立的定義。
template <class T>
struct Keep {
    T member;
};

using Flags = std::ios_base::fmtflags;

#pragma optimize("", off)
void keep(...) {}
#pragma optimize("", on)

}  // namespace

extern "C" void piculet_portable_crt() {
    keep(Keep<bool (std::ios_base::*)() const>{&std::ios_base::good},
         Keep<bool (std::ios_base::*)() const>{&std::ios_base::eof},
         Keep<bool (std::ios_base::*)() const>{&std::ios_base::bad},
         Keep<bool (std::ios_base::*)() const>{&std::ios_base::fail},
         Keep<bool (std::ios_base::*)() const>{&std::ios_base::operator!},
         Keep<bool (std::ios_base::*)() const>{&std::ios_base::operator bool},
         Keep<Flags (std::ios_base::*)(Flags)>{&std::ios_base::setf},
         Keep<Flags (std::ios_base::*)(Flags, Flags)>{&std::ios_base::setf},
         Keep<void (std::ios_base::*)(Flags)>{&std::ios_base::unsetf},
         Keep<const char* (std::ctype<char>::*)(char*, const char*) const>{&std::ctype<char>::tolower},
         Keep<const char* (std::ctype<char>::*)(char*, const char*) const>{&std::ctype<char>::toupper},
         &std::cerr, &std::cout, &std::clog, &std::wclog, &std::wcerr, &std::wcout,
         new std::codecvt<wchar_t, char, std::mbstate_t>(std::size_t{0}),
         new std::ctype<char>(nullptr, false, 0));
}
