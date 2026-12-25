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
    $script:report += '{0,-16} {1,6:N0} MB residente {2,6:N0} MB privada' -f $Case, ($app.WorkingSet64 / 1MB), ($app.PrivateMemorySize64 / 1MB)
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

  # Mapa, suministro, relaciones y libros de Excel con la demo geográfica.
  Invoke-Tool load_demo_graph @{ demo = 'geo_supply'; discard_changes = $true } | Out-Null
  Start-Sleep 5
  Measure-App 'Demo geográfica'
  Invoke-Tool style_and_filter @{ mode = 'map'; color_by = 'category' } | Out-Null
  Start-Sleep 5
  Measure-App 'Con el mapa'
  Save-Screen 'mapa'
  $flow = Invoke-Tool compute_min_cost_flow
  if ($flow.total_cost -le 0) { throw 'El flujo de coste mínimo no tiene coste' }
  $zone = Invoke-Tool simulate_regional_failure @{ country = 'China' }
  if ($zone.nodes_in_zone -lt 1 -or $zone.supply.no_longer_served -le 0) { throw 'El escenario geográfico no coincide' }
  Start-Sleep 3
  Save-Screen 'escenario'
  Invoke-Tool reset_view | Out-Null
  if ((Invoke-Tool predict_links).total -lt 1) { throw 'No hay enlaces sugeridos' }
  $found = Invoke-Tool resolve_locations
  if ($found.already_located + $found.resolved_count + $found.pending_count -ne 150) { throw 'Faltan ubicaciones' }
  foreach ($f in 'xlsx', 'png', 'svg', 'html') {
    $file = Join-Path $Out "suministro.$f"
    Invoke-Tool save_project @{ path = $file; format = $f; overwrite = $true } | Out-Null
    if ((Get-Item $file).Length -lt 1000) { throw "Archivo $f vacío" }
  }
  $book = Invoke-Tool import_graph @{ path = (Join-Path $Out 'suministro.xlsx'); discard_changes = $true }
  if ($book.nodes -ne 150 -or $book.edges -ne 396) { throw "El libro de Excel no coincide: $($book.nodes) nodos, $($book.edges) aristas" }
  $report += '{0,-16} {1,6:N1} MB' -f 'GraphAxis.exe', ((Get-Item $Exe).Length / 1MB)
  if ($app.HasExited) { throw 'GraphAxis se cerró durante la prueba' }
  $report | Tee-Object (Join-Path $Out 'memoria.txt')
} finally {
  if (-not $app.HasExited) { $app.Kill() }
}
