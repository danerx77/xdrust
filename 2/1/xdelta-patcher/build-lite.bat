@echo off
setlocal EnableExtensions
cd /d "%~dp0"
title XDelta Patcher Lite - budowanie EXE

rem ============================================================
rem  build-lite.bat [lite|mini|both]
rem    lite - LITE: STOSOWANIE + BUDOWANIE patchy .xdp   -> release\XDelta-Patcher-Lite-wersja.exe
rem    mini - LITE MINI: tylko STOSOWANIE patchy .xdp    -> release\XDelta-Patcher-Mini-wersja.exe
rem    both - obie wersje Lite
rem  Bez argumentu pokazuje menu. NIE wymaga Node.js ani npm - tylko Windows 10/11 (csc.exe z .NET Framework 4.x)
rem  i internetu przy pierwszym uruchomieniu (pobranie xdelta3.exe).
rem  Cala praca jest w scripts\build-lite.ps1 - tu jest tylko wybor wersji, uruchomienie i pause.
rem  (bez blokow if z nawiasami i bez polecenia find - patrz AGENTS.md)
rem ============================================================

set "VAR=%~1"
if /i "%VAR%"=="lite" goto :var_ok
if /i "%VAR%"=="mini" goto :var_ok
if /i "%VAR%"=="both" goto :var_ok
if /i "%VAR%"=="all" goto :var_all

echo ============================================================
echo   XDelta Patcher Lite - wybierz wersje do zbudowania
echo ============================================================
echo.
echo   [1] LITE      - stosowanie + BUDOWANIE patchy
echo   [2] LITE MINI - tylko stosowanie patchy, najmniejszy EXE
echo   [3] OBIE wersje
echo.
choice /c 123 /n /m "Wybierz 1, 2 lub 3: "
if errorlevel 3 goto :var_all
if errorlevel 2 goto :pick_mini
set "VAR=lite"
goto :var_ok
:pick_mini
set "VAR=mini"
goto :var_ok
:var_all
set "VAR=both"

:var_ok
echo.
echo ============================================================
echo   XDelta Patcher Lite - budowanie bez Node.js - wariant: %VAR%
echo ============================================================
echo.

powershell -NoProfile -ExecutionPolicy Bypass -File "%~dp0scripts\build-lite.ps1" -Variant %VAR%
if errorlevel 1 goto :fail

echo.
echo ============================================================
echo   GOTOWE!  Plik EXE znajduje sie w folderze:  release\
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
