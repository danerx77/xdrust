@echo off
setlocal EnableExtensions
chcp 65001 >nul
cd /d "%~dp0"
title XDelta Folder Patcher - budowanie wersji RUST

rem ============================================================
rem  build-rust.bat [full|lite|mini|all|test]
rem    full - PELNA wersja w Rust (egui): budowanie + stosowanie patchy, podglad dopasowania, sumy kontrolne
rem    lite - LITE w Rust: stosowanie + budowanie patchy
rem    mini - MINI w Rust: tylko stosowanie patchy (krotkie napisy)
rem    all  - wszystkie trzy wersje + program wiersza polecen xdp.exe (domyslnie)
rem    test - cargo test (testy rdzenia i przeplywow budowa - stosowanie)
rem  Wymagany jest tylko Rust (https://rustup.rs) - Node.js, .NET ani xdelta3.exe NIE sa potrzebne:
rem  silnik delt VCDIFF jest wbudowany w program.
rem
rem  UWAGA (dla edytujacych): te same zasady co w build.bat - ASCII, CRLF, bez blokow if z nawiasami w tekscie,
rem  narzedzi systemowych nie wolamy bez pelnej sciezki, kazda sciezka konczy sie na :done albo :fail z pause.
rem ============================================================

rem --- po dwukliku (bez konsoli) uruchom ponownie w oknie, ktore sie samo nie zamknie ---
if defined XDP_KEEP goto :start
set "XDP_KEEP=1"
echo %cmdcmdline% | "%SystemRoot%\System32\find.exe" /i "%~nx0" >nul 2>nul
if errorlevel 1 goto :start
cmd /k call "%~f0" %*
exit /b 0

:start
set "MODE=%~1"
if "%MODE%"=="" set "MODE=all"
where cargo >nul 2>nul
if errorlevel 1 goto :no_cargo

for /f "usebackq delims=" %%v in (`powershell -NoProfile -Command "[string](ConvertFrom-Json (Get-Content -Raw package.json)).version"`) do set "VER=%%v"
if "%VER%"=="" set "VER=dev"

echo ============================================================
echo   Tryb: %MODE%   wersja programu: %VER%
echo ============================================================
echo.
cd rust
if /i "%MODE%"=="test" goto :do_test
if /i "%MODE%"=="full" goto :do_full
if /i "%MODE%"=="lite" goto :do_lite
if /i "%MODE%"=="mini" goto :do_mini
if /i "%MODE%"=="all" goto :do_all
echo [BLAD] Nieznany tryb: %MODE% - uzyj full, lite, mini, all albo test
goto :fail

:do_test
echo [Rust] cargo test ...
cargo test --release --no-default-features
if errorlevel 1 goto :fail
goto :done_test

:do_full
echo [Rust] Budowanie wersji PELNEJ ...
cargo build --release --bin xdp-full
if errorlevel 1 goto :fail
goto :copy_files

:do_lite
echo [Rust] Budowanie wersji LITE ...
cargo build --release --bin xdp-lite
if errorlevel 1 goto :fail
goto :copy_files

:do_mini
echo [Rust] Budowanie wersji MINI ...
cargo build --release --bin xdp-mini
if errorlevel 1 goto :fail
goto :copy_files

:do_all
echo [Rust] Budowanie wszystkich wersji - pelna, lite, mini oraz xdp.exe ...
cargo build --release --bins
if errorlevel 1 goto :fail

:copy_files
cd ..
if not exist release mkdir release
if not exist bin mkdir bin
if exist "rust\target\release\xdp-full.exe" copy /y "rust\target\release\xdp-full.exe" "release\XDelta-Folder-Patcher-%VER%-Rust.exe" >nul
if exist "rust\target\release\xdp-lite.exe" copy /y "rust\target\release\xdp-lite.exe" "release\XDelta-Patcher-Lite-%VER%-Rust.exe" >nul
if exist "rust\target\release\xdp-mini.exe" copy /y "rust\target\release\xdp-mini.exe" "release\XDelta-Patcher-Mini-%VER%-Rust.exe" >nul
if exist "rust\target\release\xdp.exe" copy /y "rust\target\release\xdp.exe" "release\xdp-%VER%.exe" >nul
rem wzorce samodzielnych patcherow .exe (program szuka ich obok siebie i w bin\)
if exist "rust\target\release\xdp-mini.exe" copy /y "rust\target\release\xdp-mini.exe" "bin\xdp-mini.exe" >nul
if exist "rust\target\release\xdp-lite.exe" copy /y "rust\target\release\xdp-lite.exe" "bin\xdp-lite.exe" >nul

echo.
echo ============================================================
echo   GOTOWE!  Pliki EXE znajduja sie w folderze:  release\
echo     PELNA     - XDelta-Folder-Patcher-wersja-Rust.exe
echo     LITE      - XDelta-Patcher-Lite-wersja-Rust.exe
echo     MINI      - XDelta-Patcher-Mini-wersja-Rust.exe
echo     WIERSZ POLECEN - xdp-wersja.exe
echo ============================================================
if exist release start "" explorer release
echo.
pause
exit /b 0

:done_test
cd ..
echo.
echo Testy zakonczone powodzeniem.
pause
exit /b 0

:no_cargo
echo [BLAD] Nie znaleziono polecenia cargo - zainstaluj Rust z https://rustup.rs i uruchom ten plik ponownie.
echo        Na Windows wybierz domyslny profil - potrzebne sa Visual Studio Build Tools - C++.
goto :fail

:fail
cd /d "%~dp0"
echo.
echo ============================================================
echo   BUDOWANIE NIE POWIODLO SIE - patrz komunikaty powyzej
echo ============================================================
echo Wskazowka: wymagany jest Rust 1.89 lub nowszy - zaktualizuj poleceniem: rustup update stable
echo.
pause
exit /b 1
