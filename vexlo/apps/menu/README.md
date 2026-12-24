# Lo menu

Countant (VarLed viewer) and Wakebouy (ADS observer) in one window.

```
cargo run --release -p menu-vexlo
cargo run --release -p menu-vexlo -- --check    # print what is found, no window
```

Menu: Up/Down, Enter or click opens, digits type an ADS region id, `r` rescans, `q` quits.
Inside a tool: F1, `q` or Esc go back to the menu; F2 Countant; F3 Wakebouy. An opened tool keeps running in the
background (so Countant also keeps a region with an idle timeout alive until you quit).

## Finding the libraries

No settings are needed if the `VarLed` and `ads` folders are near `lo-suite` (for example side by side) or in
Documents (or one folder below it), with the library built into their `build` folder. `VARLED_LIB` / `ADS_LIB` override
the search. A library is only used if its ABI and struct layout match. While one is loaded Windows will not let you
rebuild it, so close the app first.

Build VarLed, from its folder:

```
cmake -S . -B build
cmake --build build --config Release
```

Build ADS on Windows with MSYS2 gcc (MSVC cannot build it: it uses GCC built-ins), from its folder, in cmd:

```
set PATH=C:\msys64\ucrt64\bin;%PATH%
mkdir build
gcc -std=gnu11 -O2 -shared -static -DADS_BUILD_DLL -Iinclude -Isrc src/ads_region.c src/ads_synchronizer.c src/ads_state_table.c src/ads_allocator.c src/ads_dispatcher.c src/ads_api.c -o build\ads.dll
```

On Linux: `mkdir -p build && gcc -std=gnu11 -O2 -shared -fPIC -DADS_BUILD_DLL -Iinclude -Isrc src/ads_*.c -o build/libads.so -lpthread`

## Regions

VarLed regions are listed from `%TEMP%` (Linux: `/dev/shm`). ADS regions on Windows are named mappings, listed through
ntdll's object directory calls; that path has been type-checked but never run, so if no ADS region shows up while a
program has one, type its id.

Tests: `cargo test -p menu-vexlo -p countant-vexlo -p wakebouy-vexlo -p lo-finder` (set `VARLED_LIB` and `ADS_LIB` to
include the tests against the real libraries).
