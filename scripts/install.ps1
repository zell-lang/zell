# Installs a Zell toolchain on Windows (docs/PLATFORMS.md, "Установка"):
#
#   irm https://raw.githubusercontent.com/zell-lang/zell/master/scripts/install.ps1 | iex
#   .\install.ps1 [-Version X.Y.Z] [-Dir $env:USERPROFILE\.zell] [-From zell-X-windows-amd64.tar.gz]
#
# Downloads zell-<version>-windows-amd64.tar.gz ($env:ZELL_DIST_URL, default
# the GitHub release), checks its .sha256 and unpacks it with tar.exe (built
# into Windows 10 1803+) straight into <Dir> ($env:ZELL_HOME, else
# %USERPROFILE%\.zell), one root like Go's GOROOT: <Dir>\bin, std, targets,
# tools, VERSION. An update replaces bin, std, targets and tools in place; the
# package store and the rest of <Dir> are kept. <Dir>\bin goes to the user's
# PATH. The toolchain is self-contained (bin\lld.exe, the MSVC runtime DLLs and
# the link inputs of every target): nothing else needs to be installed.
# Not runnable on the Linux CI that builds the release; tested by hand.
param(
    [string]$Version = $(if ($env:ZELL_VERSION) { $env:ZELL_VERSION } else { "latest" }),
    [string]$Dir = $(if ($env:ZELL_HOME) { $env:ZELL_HOME } else { Join-Path $env:USERPROFILE ".zell" }),
    [string]$From = ""
)
$ErrorActionPreference = "Stop"
$hostName = "windows-amd64"
$tmp = Join-Path ([System.IO.Path]::GetTempPath()) ("zell-install-" + [guid]::NewGuid())
New-Item -ItemType Directory -Path $tmp | Out-Null
try {
    if ($From) {
        $archive = $From
    } else {
        $base = if ($env:ZELL_DIST_URL) { $env:ZELL_DIST_URL } else { "https://github.com/zell-lang/zell/releases" }
        if ($Version -eq "latest") {
            $vurl = if ($env:ZELL_DIST_URL) { "$base/VERSION" } else { "$base/latest/download/VERSION" }
            Invoke-WebRequest $vurl -OutFile (Join-Path $tmp "VERSION") -UseBasicParsing
            $Version = (Get-Content (Join-Path $tmp "VERSION") -Raw).Trim()
        }
        $url = if ($env:ZELL_DIST_URL) { $env:ZELL_DIST_URL } else { "https://github.com/zell-lang/zell/releases/download/v$Version" }
        $file = "zell-$Version-$hostName.tar.gz"
        $archive = Join-Path $tmp $file
        Write-Host "downloading $url/$file"
        Invoke-WebRequest "$url/$file" -OutFile $archive -UseBasicParsing
        try {
            Invoke-WebRequest "$url/$file.sha256" -OutFile "$archive.sha256" -UseBasicParsing
            $want = ((Get-Content "$archive.sha256" -Raw) -split '\s+')[0].ToLower()
            $got = (Get-FileHash $archive -Algorithm SHA256).Hash.ToLower()
            if ($want -and $want -ne $got) { throw "checksum mismatch ($got, expected $want)" }
        } catch {
            if ($_.Exception.Message -like "checksum mismatch*") { throw }
            Write-Host "note: no checksum file next to the archive; not verified"
        }
    }
    New-Item -ItemType Directory -Force -Path $Dir | Out-Null
    # Windows' own bsdtar, not a GNU tar from Git or MSYS earlier on PATH
    # (that one reads "C:" as a remote host).
    $tar = Join-Path $env:SystemRoot "System32\tar.exe"
    if (-not (Test-Path $tar)) { $tar = "tar" }
    # An earlier install here (VERSION marks it): drop what the archive
    # brings, so files removed upstream do not linger. Only then, so a -Dir
    # that is not a zell root never loses its own bin\ or tools\.
    $old = Join-Path $Dir "VERSION"
    $previous = if (Test-Path $old) { (Get-Content $old -Raw).Trim() } else { "" }
    if ($previous) {
        foreach ($d in "bin", "std", "targets", "tools") {
            $p = Join-Path $Dir $d
            try {
                if (Test-Path $p) { Remove-Item -Recurse -Force $p }
            } catch {
                throw "cannot replace $p (is zell or zell-lsp still running, e.g. in an IDE?): $($_.Exception.Message)"
            }
        }
    }
    & $tar -xzf $archive -C $Dir --strip-components 1
    if ($LASTEXITCODE -ne 0) { throw "tar failed" }
    $version = (Get-Content (Join-Path $Dir "VERSION") -Raw).Trim()
    $bin = Join-Path $Dir "bin"
    # The versioned layout of earlier installers (<Dir>\toolchain\zell-<ver>-<host>).
    $legacy = Join-Path $Dir "toolchain"
    if (Test-Path (Join-Path $legacy "zell-*")) {
        Remove-Item -Recurse -Force $legacy
        Write-Host "removed the old versioned toolchains in $legacy"
    }
    $path = [Environment]::GetEnvironmentVariable("Path", "User")
    $parts = @($path -split ';' | Where-Object { $_ -and ($_ -notlike "*\.zell\toolchain\zell-*\bin") -and ($_.TrimEnd('\') -ne $bin) })
    [Environment]::SetEnvironmentVariable("Path", (@($bin) + $parts) -join ';', "User")
    $what = if ($previous -and $previous -ne $version) { "updated $previous -> $version" } else { "installed $version" }
    Write-Host "$what in $Dir; $bin is on the user PATH (open a new terminal)"
    & (Join-Path $bin "zell.exe") doctor *> $null
    if ($LASTEXITCODE -ne 0) { Write-Host "note: ``zell doctor`` reports a problem with the toolchain" }
} finally {
    Remove-Item -Recurse -Force $tmp -ErrorAction SilentlyContinue
}
