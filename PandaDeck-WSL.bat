@echo off
setlocal
set "WIN_DIR=%~dp0"
if "%WIN_DIR:~-1%"=="\" set "WIN_DIR=%WIN_DIR:~0,-1%"
for /f "usebackq delims=" %%i in (`wsl -- wslpath -a "%WIN_DIR%"`) do set "WSL_DIR=%%i"
wsl -- bash -lc "export PATH=\"\$HOME/.cargo/bin:\$PATH\"; cd \"%WSL_DIR%\" && ./panda-deck.sh %*"
