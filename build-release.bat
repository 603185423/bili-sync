@echo off
setlocal EnableExtensions

cd /d "%~dp0"
if errorlevel 1 goto :repo_error

set "TARGET=x86_64-pc-windows-msvc"
set "OUTPUT=target\%TARGET%\release\bili-sync-rs.exe"

where cargo >nul 2>nul
if errorlevel 1 goto :cargo_missing

where bun >nul 2>nul
if not errorlevel 1 (
    set "WEB_PACKAGE_MANAGER=bun"
    goto :build_web
)

where npm >nul 2>nul
if errorlevel 1 goto :web_tool_missing
set "WEB_PACKAGE_MANAGER=npm"

:build_web
echo [1/2] Building WebUI with %WEB_PACKAGE_MANAGER%...
pushd "web"
if errorlevel 1 goto :web_directory_error

if /i "%WEB_PACKAGE_MANAGER%"=="bun" (
    call bun install --frozen-lockfile
) else (
    call npm install --legacy-peer-deps --no-package-lock
)
if errorlevel 1 goto :web_build_error

if /i "%WEB_PACKAGE_MANAGER%"=="bun" (
    call bun run build
) else (
    call npm run build
)
if errorlevel 1 goto :web_build_error
popd

echo [2/2] Building Windows Release executable...
call cargo build --locked --release --target "%TARGET%" -p bili_sync --bin bili-sync-rs
if errorlevel 1 goto :rust_build_error

if not exist "%OUTPUT%" goto :output_missing

echo.
echo Build completed successfully.
echo EXE: %CD%\%OUTPUT%
exit /b 0

:web_build_error
set "BUILD_EXIT_CODE=%ERRORLEVEL%"
popd
echo.
echo WebUI build failed with exit code %BUILD_EXIT_CODE%.
exit /b %BUILD_EXIT_CODE%

:rust_build_error
set "BUILD_EXIT_CODE=%ERRORLEVEL%"
echo.
echo Rust Release build failed with exit code %BUILD_EXIT_CODE%.
exit /b %BUILD_EXIT_CODE%

:cargo_missing
echo ERROR: cargo was not found. Install the Rust MSVC toolchain first.
exit /b 1

:web_tool_missing
echo ERROR: neither bun nor npm was found. Install Bun or Node.js first.
exit /b 1

:repo_error
echo ERROR: unable to enter the repository directory.
exit /b 1

:web_directory_error
echo ERROR: unable to enter the web directory.
exit /b 1

:output_missing
echo ERROR: build finished but %OUTPUT% was not found.
exit /b 1
