@echo off
setlocal
chcp 65001 >nul
cd /d "%~dp0"
title XDelta Folder Patcher - Rust

rem Uzycie:  run-rust.bat          - uruchamia PELNA wersje (Rust) ze zrodel
rem          run-rust.bat lite     - uruchamia wersje LITE
rem          run-rust.bat mini     - uruchamia wersje MINI

where cargo >nul 2>nul
if errorlevel 1 goto :no_cargo

set "V=%~1"
if "%V%"=="" set "V=full"
cd rust
cargo run --release --bin xdp-%V%
if errorlevel 1 goto :fail
endlocal
exit /b 0

:no_cargo
echo [BLAD] Nie znaleziono polecenia cargo. Zainstaluj Rust z https://rustup.rs
pause
endlocal
exit /b 1

:fail
echo.
echo [BLAD] Nie udalo sie zbudowac lub uruchomic programu - patrz komunikaty powyzej.
echo Wskazowka: wymagany jest Rust 1.89 lub nowszy - zaktualizuj poleceniem: rustup update stable
pause
endlocal
exit /b 1
