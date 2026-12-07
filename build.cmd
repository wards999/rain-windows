@echo off
rem Builds rain.scr with the MSVC toolchain. Usage: build.cmd [debug]
call "C:\Program Files (x86)\Microsoft Visual Studio\2022\BuildTools\VC\Auxiliary\Build\vcvars64.bat" >nul || exit /b 1
cd /d "%~dp0"
if /i "%1"=="debug" (
  cargo +stable-x86_64-pc-windows-msvc build || exit /b 1
) else (
  cargo +stable-x86_64-pc-windows-msvc build --release || exit /b 1
  copy /y target\release\rain.exe rain.scr >nul && echo Built rain.scr
)
