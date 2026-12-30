# Falha se o .exe precisar de uma DLL do Visual C++, que nem todo Windows tem.
# Uso: powershell -File .github/conferir_dlls.ps1 target/release/YT-dlp-GUI.exe
param([Parameter(Mandatory)][string]$Exe)

# Os nomes das DLLs ficam escritos dentro do .exe
$text = [Text.Encoding]::ASCII.GetString([IO.File]::ReadAllBytes((Resolve-Path $Exe)))
$found = [regex]::Matches($text, '(?i)(vcruntime\d+\w*|msvcp\d+\w*|api-ms-win-crt-[\w-]+)\.dll') |
    ForEach-Object { $_.Value.ToLower() } | Sort-Object -Unique
if ($found) {
    Write-Output "ERRO: o .exe depende de: $($found -join ', '). Veja .cargo/config.toml."
    exit 1
}
Write-Output "OK: o .exe não depende do Visual C++."
