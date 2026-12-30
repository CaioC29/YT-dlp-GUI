# Confere, no GitHub Actions, se o app cola sozinho o link copiado.
#
# Não rode no seu computador: ele troca o que está na área de transferência.
param([string]$App)
Add-Type -AssemblyName UIAutomationClient, UIAutomationTypes
Add-Type @"
using System; using System.Runtime.InteropServices;
public class Janela {
    [DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr janela, int modo);
    [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr janela);
}
"@
$um = "https://www.youtube.com/watch?v=jNQXAC9IVRw"
$outro = "https://www.youtube.com/watch?v=aqz-KE-bpKQ"

function Procurar($nome, $tipo) {
    $porNome = New-Object Windows.Automation.PropertyCondition ([Windows.Automation.AutomationElement]::NameProperty), $nome
    $porTipo = New-Object Windows.Automation.PropertyCondition ([Windows.Automation.AutomationElement]::ControlTypeProperty), $tipo
    $raiz = [Windows.Automation.AutomationElement]::FromHandle($processo.MainWindowHandle)
    $raiz.FindFirst([Windows.Automation.TreeScope]::Descendants, (New-Object Windows.Automation.AndCondition $porNome, $porTipo))
}
function Ler-Link {
    $campo = Procurar "Link do vídeo ou playlist" ([Windows.Automation.ControlType]::Edit)
    $campo.GetCurrentPattern([Windows.Automation.ValuePattern]::Pattern).Current.Value
}
function Esperar($oque, $segundos, $condicao) {
    $fim = (Get-Date).AddSeconds($segundos)
    while ((Get-Date) -lt $fim) {
        try { if (& $condicao) { Write-Output "OK: $oque"; return } } catch { }
        Start-Sleep -Milliseconds 300
    }
    $link = try { Ler-Link } catch { "não consegui ler: $_" }
    Write-Output "::error::Falhou: $oque. No campo do link: '$link'"
    Stop-Process -Id $processo.Id -ErrorAction SilentlyContinue
    exit 1
}

Set-Clipboard "isto não é um link"
$processo = Start-Process $App -PassThru
Esperar "o app ficou pronto" 90 { $processo.Refresh(); Procurar "Baixar" ([Windows.Automation.ControlType]::Button) }
Start-Sleep 1
Esperar "não colou um texto qualquer" 2 { (Ler-Link) -eq "" }

# Copia um link e volta para o app
Set-Clipboard $um
[void][Janela]::ShowWindow($processo.MainWindowHandle, 6)  # minimiza
Start-Sleep 1
[void][Janela]::ShowWindow($processo.MainWindowHandle, 9)  # restaura
[void][Janela]::SetForegroundWindow($processo.MainWindowHandle)
Esperar "colou sozinho ao voltar para o app" 10 { (Ler-Link) -eq $um }

Set-Clipboard "  $outro  "
$botao = Procurar "Colar" ([Windows.Automation.ControlType]::Button)
$botao.GetCurrentPattern([Windows.Automation.InvokePattern]::Pattern).Invoke()
Esperar "o botão Colar troca o link" 10 { (Ler-Link) -eq $outro }

Stop-Process -Id $processo.Id
exit 0
