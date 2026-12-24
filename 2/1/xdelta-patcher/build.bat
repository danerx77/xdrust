@echo off
setlocal EnableExtensions
chcp 65001 >nul
cd /d "%~dp0"
title XDelta Folder Patcher - budowanie EXE

rem ============================================================
rem  build.bat [full|lite|mini|all]
rem    full - PELNA wersja (Electron): budowanie + stosowanie patchy, sumy, duzy portable EXE  - wymaga Node.js
rem    lite - LITE (WinForms): STOSOWANIE + BUDOWANIE patchy, maly EXE (ok. 0,5 MB)          - Node.js NIE jest potrzebny
rem    mini - LITE MINI (WinForms): tylko STOSOWANIE patchy, najmniejszy EXE (ok. 0,4 MB)    - Node.js NIE jest potrzebny
rem    all  - wszystkie trzy wersje
rem    rust - wszystkie trzy wersje w RUST (wolaj build-rust.bat) - tylko Rust, bez Node.js i bez xdelta3.exe
rem  Bez argumentu pokazuje menu wyboru.
rem  Same wersje Lite mozna tez zbudowac plikiem build-lite.bat (bez Node.js).
rem
rem  UWAGA (dla edytujacych):
rem   - NIE uzywamy blokow if ( ... ) z tekstem zawierajacym nawiasy - zamykajacy nawias w komunikacie
rem     konczy blok, cmd zglasza blad skladni i okno zamyka sie bez komunikatu. Zamiast blokow: goto + etykiety.
rem   - NIE wywolujemy polecenia find bez pelnej sciezki: gdy w PATH jest Git lub MSYS, find to narzedzie
rem     uniksowe i zglasza blad find: /i: No such file or directory.
rem   - Wersje Lite buduje skrypt scripts\build-lite.ps1 (sciezki wzgledne, bez cudzyslowow w csc).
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
if /i "%MODE%"=="full" goto :mode_ok
if /i "%MODE%"=="lite" goto :mode_ok
if /i "%MODE%"=="mini" goto :mode_ok
if /i "%MODE%"=="all" goto :mode_ok
if /i "%MODE%"=="rust" goto :mode_ok

echo ============================================================
echo   XDelta Folder Patcher - wybierz wersje do zbudowania
echo ============================================================
echo.
echo   [1] PELNA       - Electron: budowanie + stosowanie patchy, duzy portable EXE - wymaga Node.js
echo   [2] LITE        - budowanie + stosowanie patchy, maly EXE, bez Node.js
echo   [3] LITE MINI   - tylko stosowanie patchy, najmniejszy EXE, bez Node.js
echo   [4] WSZYSTKIE TRZY
echo   [5] RUST         - pelna + lite + mini napisane w Rust, tylko Rust - bez Node.js
echo.
choice /c 12345 /n /m "Wybierz 1, 2, 3, 4 lub 5: "
if errorlevel 5 goto :pick_rust
if errorlevel 4 goto :pick_all
if errorlevel 3 goto :pick_mini
if errorlevel 2 goto :pick_lite
set "MODE=full"
goto :mode_ok
:pick_lite
set "MODE=lite"
goto :mode_ok
:pick_mini
set "MODE=mini"
goto :mode_ok
:pick_all
set "MODE=all"
goto :mode_ok
:pick_rust
set "MODE=rust"

:mode_ok
echo.
echo ============================================================
echo   Tryb: %MODE%
echo ============================================================
echo.

if /i "%MODE%"=="rust" goto :do_rust
rem Wersje Lite nie potrzebuja Node.js - od razu do kompilacji
if /i "%MODE%"=="lite" goto :do_lite
if /i "%MODE%"=="mini" goto :do_mini

where node >nul 2>nul
if errorlevel 1 goto :no_node
where npm >nul 2>nul
if errorlevel 1 goto :no_node
goto :step_npm

:no_node
echo [BLAD] Nie znaleziono Node.js lub npm - potrzebne do wersji PELNEJ.
echo        Zainstaluj wersje LTS z https://nodejs.org/ i uruchom ten plik ponownie.
echo        Wersje LITE i LITE MINI zbudujesz bez Node.js plikiem build-lite.bat
goto :fail

:step_npm
echo [1/4] Instalacja zaleznosci - npm install ...
call npm install --no-audit --no-fund
if errorlevel 1 goto :fail

echo.
echo [2/4] Pobieranie xdelta3.exe 3.3.0 - jesli brak w folderze bin ...
call node scripts\get-xdelta.cjs
if errorlevel 1 goto :fail
if not exist "bin\xdelta3.exe" goto :no_xdelta
goto :do_full

:no_xdelta
echo [BLAD] Brak pliku bin\xdelta3.exe - pobierz go recznie z https://github.com/jmacd/xdelta/releases
echo        i zapisz jako bin\xdelta3.exe
goto :fail

:do_full
echo.
echo [3/4] Budowanie interfejsu - Vite ...
call npm run build
if errorlevel 1 goto :fail
if not exist "dist\index.html" goto :no_dist

echo.
rem tryb all: budujemy tu obie wersje Lite naraz - w trybie full tylko wzorzec samodzielnych patcherow
set "LITEVAR=stub"
if /i "%MODE%"=="all" set "LITEVAR=both"
echo [Lite] Budowanie wzorca samodzielnych patcherow - bin\XdpApply.exe - bez Node.js ...
powershell -NoProfile -ExecutionPolicy Bypass -File "%~dp0scripts\build-lite.ps1" -Variant %LITEVAR%
if errorlevel 1 echo [UWAGA] Nie zbudowano Lite - opcja samodzielnego EXE w pelnej wersji bedzie niedostepna.

echo [4/4] Pakowanie PELNEJ aplikacji do EXE - electron-builder ...
set "CSC_IDENTITY_AUTO_DISCOVERY=false"
call npx electron-builder --win --x64 --config electron-builder.yml
if errorlevel 1 goto :eb_fail
goto :done

:do_rust
echo [Rust] Budowanie wszystkich wersji w Rust - build-rust.bat ...
call "%~dp0build-rust.bat" all
exit /b %errorlevel%

:do_lite
echo [Lite] Budowanie wersji LITE - stosowanie i budowanie patchy - bez Node.js ...
powershell -NoProfile -ExecutionPolicy Bypass -File "%~dp0scripts\build-lite.ps1" -Variant lite
if errorlevel 1 goto :fail
goto :done

:do_mini
echo [Lite] Budowanie wersji LITE MINI - tylko stosowanie patchy - bez Node.js ...
powershell -NoProfile -ExecutionPolicy Bypass -File "%~dp0scripts\build-lite.ps1" -Variant mini
if errorlevel 1 goto :fail
goto :done

:no_dist
echo [BLAD] Po budowaniu interfejsu brak pliku dist\index.html
goto :fail

:eb_fail
echo.
echo Wskazowka: jesli blad dotyczy symbolic link, wlacz Tryb dewelopera w Windows
echo            albo uruchom ten plik jako Administrator.
goto :fail

:done
echo.
echo ============================================================
echo   GOTOWE!  Pliki EXE znajduja sie w folderze:  release\
echo     PELNA     - XDelta-Folder-Patcher-wersja-portable.exe
echo     LITE      - XDelta-Patcher-Lite-wersja.exe
echo     LITE MINI - XDelta-Patcher-Mini-wersja.exe
echo ============================================================
if exist release start "" explorer release
echo.
pause
exit /b 0

:fail
echo.
echo ============================================================
echo   BUDOWANIE NIE POWIODLO SIE - patrz komunikaty powyzej
echo ============================================================
echo.
pause
exit /b 1
