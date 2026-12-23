# Arranca GraphAxis, edita y guarda un proyecto por MCP y mide memoria.
param([string]$Exe = 'target/release/GraphAxis.exe', [string]$Out = 'smoke')
$ErrorActionPreference = 'Stop'
$Out = (New-Item -ItemType Directory -Force $Out).FullName
$port = 47999
$env:GRAPHAXIS_CONFIG_DIR = Join-Path $Out 'config'
New-Item -ItemType Directory -Force $env:GRAPHAXIS_CONFIG_DIR | Out-Null
@{ enabled = $true; port = $port; token = ''; allow_write = $true } | ConvertTo-Json |
  Set-Content (Join-Path $env:GRAPHAXIS_CONFIG_DIR 'mcp.json')

function Invoke-Tool([string]$Name, [hashtable]$Arguments = @{}) {
  $body = @{ jsonrpc = '2.0'; id = 1; method = 'tools/call'; params = @{ name = $Name; arguments = $Arguments } }
  $r = Invoke-RestMethod "http://127.0.0.1:$port/mcp" -Method Post -ContentType 'application/json' -TimeoutSec 60 `
    -Body ($body | ConvertTo-Json -Depth 20)
  if ($r.error) { throw "${Name}: $($r.error.message)" }
  if ($r.result.isError) { throw "${Name}: $($r.result.content[0].text)" }
  $r.result.structuredContent
}

function Save-Screen([string]$Name) {
  Add-Type -AssemblyName System.Windows.Forms, System.Drawing
  $b = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds
  $bmp = New-Object System.Drawing.Bitmap $b.Width, $b.Height
  [System.Drawing.Graphics]::FromImage($bmp).CopyFromScreen($b.Location, [System.Drawing.Point]::Empty, $b.Size)
  $bmp.Save((Join-Path $Out "$Name.png"))
}

$app = Start-Process $Exe -PassThru
try {
  $limit = (Get-Date).AddSeconds(60)
  while ($true) {
    if ($app.HasExited) { throw "GraphAxis terminó al arrancar con el código $($app.ExitCode)" }
    try { Invoke-WebRequest "http://127.0.0.1:$port/mcp" -SkipHttpErrorCheck -TimeoutSec 2 | Out-Null; break }
    catch { if ((Get-Date) -gt $limit) { throw 'GraphAxis no respondió en 60 segundos' }; Start-Sleep 1 }
  }
  Start-Sleep 4
  $report = @()
  function Measure-App([string]$Case) {
    $app.Refresh()
    $script:report += '{0,-14} {1,6:N0} MB residente {2,6:N0} MB privada' -f $Case, ($app.WorkingSet64 / 1MB), ($app.PrivateMemorySize64 / 1MB)
  }
  Measure-App 'Sin datos'
  foreach ($n in 800, 10000, 50000) {
    Invoke-Tool generate_graph @{ kind = 'barabasi_albert'; target = 'new_project'; discard_changes = $true; parameters = @{ nodes = $n; links = 4 } } | Out-Null
    Start-Sleep 8
    Measure-App "$n nodos"
    Save-Screen "nodos-$n"
  }
  Invoke-Tool create_project @{ name = 'Prueba'; template = 'dependencies'; discard_changes = $true } | Out-Null
  Invoke-Tool add_edges @{ create_missing_nodes = $true; edges = @(@{ source = 'ui'; target = 'api' }, @{ source = 'api'; target = 'datos'; weight = 3 }) } | Out-Null
  Start-Sleep 10
  Save-Screen 'edicion'
  $project = Join-Path $Out 'prueba.graphaxis'
  Invoke-Tool save_project @{ path = $project; overwrite = $true } | Out-Null
  Invoke-Tool save_project @{ path = (Join-Path $Out 'prueba.svg'); format = 'svg'; overwrite = $true } | Out-Null
  if ((Invoke-Tool undo).undone.Count -ne 1) { throw 'No se pudo deshacer' }
  if ((Invoke-Tool compare_graphs @{ path = $project }).nodes.removed -ne 3) { throw 'La comparación no coincide' }
  if ($app.HasExited) { throw 'GraphAxis se cerró durante la prueba' }
  $report | Tee-Object (Join-Path $Out 'memoria.txt')
} finally {
  if (-not $app.HasExited) { $app.Kill() }
}
