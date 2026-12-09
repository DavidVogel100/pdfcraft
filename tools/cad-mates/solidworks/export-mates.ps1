# Writes the mates of the assembly open in SOLIDWORKS to <assembly>.mates.json,
# next to the assembly, for pdfcraft's 3D viewer (see MATES-PLAN.md).
# Run export-mates.cmd while the assembly is the active window in SOLIDWORKS.
# It only reads: nothing in the assembly is changed or saved.
param([string]$Out)

$ErrorActionPreference = 'Stop'

function Stop-WithMessage([string]$text) {
    Write-Host ""
    Write-Host $text -ForegroundColor Red
    exit 1
}

# SOLIDWORKS 2016 and later list themselves as "SolidWorks_PID_<n>" in the
# running object table, not under SldWorks.Application.
Add-Type -TypeDefinition @'
using System; using System.Runtime.InteropServices; using System.Runtime.InteropServices.ComTypes;
public static class SwRot {
  [DllImport("ole32.dll")] static extern int GetRunningObjectTable(int r, out IRunningObjectTable t);
  [DllImport("ole32.dll")] static extern int CreateBindCtx(int r, out IBindCtx c);
  public static object Find() {
    IRunningObjectTable t; GetRunningObjectTable(0, out t);
    IEnumMoniker e; t.EnumRunning(out e);
    IBindCtx c; CreateBindCtx(0, out c);
    var m = new IMoniker[1];
    while (e.Next(1, m, IntPtr.Zero) == 0) {
      string n; m[0].GetDisplayName(c, null, out n);
      if (n.StartsWith("SolidWorks_PID_", StringComparison.OrdinalIgnoreCase)) { object o; t.GetObject(m[0], out o); return o; }
    }
    return null;
  }
}
'@
$sw = $null
try { $sw = [SwRot]::Find() } catch { }
if ($null -eq $sw) {
    try { $sw = [System.Runtime.InteropServices.Marshal]::GetActiveObject('SldWorks.Application') } catch { }
}
if ($null -eq $sw) {
    Stop-WithMessage "SOLIDWORKS is not open (or it runs as administrator and this script does not). Open the assembly in SOLIDWORKS, then run this again."
}

# Calls through IDispatch by name. PowerShell's own COM adapter needs the
# SOLIDWORKS type library and fails with TYPE_E_ELEMENTNOTFOUND without it.
function X($obj, [string]$name) {
    if ($null -eq $obj) { return $null }
    $flags = [System.Reflection.BindingFlags]'InvokeMethod, GetProperty'
    [System.__ComObject].InvokeMember($name, $flags, $null, $obj, [object[]]$args)
}
function Try-X($obj, [string]$name) {
    try { X $obj $name @args } catch { $null }
}

$doc = X $sw 'ActiveDoc'
if ($null -eq $doc) { Stop-WithMessage "No document is open in SOLIDWORKS." }
$path = X $doc 'GetPathName'
if ($path -notmatch '\.sldasm$') { Stop-WithMessage "The active window is not an assembly: $(X $doc 'GetTitle')" }

function To-Mm($v) { [math]::Round([double]$v * 1000.0, 6) }
function Round-Unit($v) { [math]::Round([double]$v, 9) }

$kinds = @{ 0 = 'point'; 1 = 'line'; 2 = 'plane'; 3 = 'cylinder'; 4 = 'sphere'; 5 = 'set'; 6 = 'cone'; 7 = 'swept'; 8 = 'multiple'; 9 = 'surface'; 10 = 'ellipse' }
$aligns = @{ 0 = 'aligned'; 1 = 'anti-aligned'; 2 = 'closest' }

Write-Host "Reading $([IO.Path]::GetFileName($path)) ..."

# Components, every level, with where each one sits in the assembly.
$components = New-Object System.Collections.ArrayList
# Lightweight components don't give their mates' faces (SOLIDWORKS answers with the wrong part and
# kind of face), so every component must be resolved first. Nothing is resolved here: the script
# only reads.
$light = @(@(X $doc 'GetComponents' $false) | Where-Object { $null -ne $_ -and (@(1, 4) -contains (Try-X $_ 'GetSuppression2')) })
if ($light.Count -gt 0) {
    $names = ($light | Select-Object -First 5 | ForEach-Object { X $_ 'Name2' }) -join ', '
    Stop-WithMessage ("$($light.Count) parts are loaded lightweight ($names ...), and SOLIDWORKS doesn't give the mates of lightweight parts.`n" +
        "In the FeatureManager tree, right-click the top assembly and choose 'Set Lightweight to Resolved', then run this again.")
}
foreach ($c in @(X $doc 'GetComponents' $false)) {
    if ($null -eq $c) { continue }
    $xf = $null
    try {
        $a = X (X $c 'Transform2') 'ArrayData'
        $xf = @(
            (Round-Unit $a[0]), (Round-Unit $a[1]), (Round-Unit $a[2]),
            (Round-Unit $a[3]), (Round-Unit $a[4]), (Round-Unit $a[5]),
            (Round-Unit $a[6]), (Round-Unit $a[7]), (Round-Unit $a[8]),
            (To-Mm $a[9]), (To-Mm $a[10]), (To-Mm $a[11]), (Round-Unit $a[12]))
    } catch { }
    $file = $null
    try { $file = [IO.Path]::GetFileName((X $c 'GetPathName')) } catch { }
    $rec = [ordered]@{
        name       = (X $c 'Name2')
        file       = $file
        fixed      = [bool](Try-X $c 'IsFixed')
        # GetSuppression2: 0 suppressed, 1 lightweight, 2 fully resolved, 3 resolved, 4 fully
        # lightweight. IsSuppressed answers true for lightweight components too, so it can't be used.
        suppressed = ((Try-X $c 'GetSuppression2') -eq 0)
        transform  = $xf
    }
    # A sub-assembly set Flexible (Solving 1) lets its own parts move by its own mates.
    if ($file -match '\.sldasm$') { $rec.flexible = ((Try-X $c 'Solving') -eq 1) }
    [void]$components.Add($rec)
}
# Every component by its full name (Sub-1/Part-1), for placing a flexible sub-assembly's mates.
$byName = @{}
foreach ($c in @(X $doc 'GetComponents' $false)) { if ($null -ne $c) { $byName[(X $c 'Name2')] = $c } }

# A mate side SOLIDWORKS loses: for a face of a part inside a sub-assembly it can name the top
# assembly and give no face, only where the face is (point, direction, radius). The part is found by
# that: the one with a flat face through the point, or a round face of that radius about it.
$script:faceCache = $null
function Get-FaceCache {
    if ($null -ne $script:faceCache) { return $script:faceCache }
    $script:faceCache = New-Object System.Collections.ArrayList
    foreach ($c in @(X $doc 'GetComponents' $false)) {
        if ($null -eq $c -or (Try-X $c 'GetSuppression2') -eq 0) { continue }
        $bodies = @(Try-X $c 'GetBodies2' 0) | Where-Object { $null -ne $_ }
        if ($bodies.Count -eq 0) { continue }
        $inv = Try-X (Try-X $c 'Transform2') 'Inverse'
        if ($null -eq $inv) { continue }
        # Each face's shape read once: flat (normal, a point) or round (axis point, axis, radius).
        $faces = foreach ($b in $bodies) {
            foreach ($f in @(Try-X $b 'GetFaces')) {
                if ($null -eq $f) { continue }
                $sf = Try-X $f 'GetSurface'
                if ($null -eq $sf) { continue }
                if (Try-X $sf 'IsPlane') { [pscustomobject]@{ face = $f; plane = [double[]](Try-X $sf 'PlaneParams'); cyl = $null } }
                elseif (Try-X $sf 'IsCylinder') { [pscustomobject]@{ face = $f; plane = $null; cyl = [double[]](Try-X $sf 'CylinderParams') } }
            }
        }
        [void]$script:faceCache.Add(@{ name = (X $c 'Name2'); inv = $inv; faces = @($faces) })
    }
    $script:faceCache
}
function Find-Owner($p, [string]$kind, $others) {
    $mu = X $sw 'GetMathUtility'
    $tol = 1e-6
    $found = @()
    foreach ($entry in (Get-FaceCache)) {
        if ($others -contains $entry.name) { continue }
        $pt = X $mu 'CreatePoint' ([double[]]@([double]$p[0], [double]$p[1], [double]$p[2]))
        $q = X (X $pt 'MultiplyTransform' $entry.inv) 'ArrayData'
        foreach ($fc in $entry.faces) {
            if ($kind -eq 'plane' -and $null -ne $fc.plane) {
                $pp = $fc.plane
                $off = [math]::Abs($pp[0] * ($q[0] - $pp[3]) + $pp[1] * ($q[1] - $pp[4]) + $pp[2] * ($q[2] - $pp[5]))
                if ($off -gt $tol) { continue }
                $c = Try-X $fc.face 'GetClosestPointOn' $q[0] $q[1] $q[2]
                $d = if ($null -ne $c) { [math]::Sqrt(($c[0]-$q[0])*($c[0]-$q[0]) + ($c[1]-$q[1])*($c[1]-$q[1]) + ($c[2]-$q[2])*($c[2]-$q[2])) } else { 1 }
                $found += [pscustomobject]@{ name = $entry.name; d = $d }
            } elseif (@('cylinder', 'circle', 'line') -contains $kind -and $null -ne $fc.cyl) {
                $cp = $fc.cyl
                if ($p.Count -ge 7 -and [double]$p[6] -gt 0 -and [math]::Abs($cp[6] - [double]$p[6]) -gt $tol) { continue }
                $v = @(($q[0] - $cp[0]), ($q[1] - $cp[1]), ($q[2] - $cp[2]))
                $x = @(($v[1] * $cp[5] - $v[2] * $cp[4]), ($v[2] * $cp[3] - $v[0] * $cp[5]), ($v[0] * $cp[4] - $v[1] * $cp[3]))
                if ([math]::Sqrt($x[0]*$x[0] + $x[1]*$x[1] + $x[2]*$x[2]) -gt $tol) { continue }
                $found += [pscustomobject]@{ name = $entry.name; d = 0 }
            }
        }
    }
    $best = $found | Sort-Object d | Select-Object -First 1
    if ($null -ne $best -and $best.d -lt 1e-4) { return $best.name }
    $null
}

# A side of a mate read inside a flexible sub-assembly's own document ($ctx: its full name, its
# document's path, its component in the top assembly), moved into the top assembly: named in full
# (Sub-1/Part-1, or Sub-1 for the sub-assembly's own planes) and its point and direction moved by
# where that part sits in the top assembly rather than in the sub-assembly's own document, since a
# flexible sub-assembly's parts can sit elsewhere in the top. $p as EntityParams gives it (metres).
function Move-ToTop($ctx, $rc, $p) {
    $mu = X $sw 'GetMathUtility'
    $own = ($null -eq $rc -or (Try-X $rc 'GetPathName') -eq $ctx.path)
    if ($own) {
        $name = $ctx.name
        $steps = @((X $ctx.comp 'Transform2'))
    } else {
        $name = "$($ctx.name)/$(X $rc 'Name2')"
        $top = $byName[$name]
        if ($null -eq $top) { return $null }
        $steps = @((X (X $rc 'Transform2') 'Inverse'), (X $top 'Transform2'))
    }
    $q = $p
    if ($null -ne $p -and $p.Count -ge 6) {
        $pt = X $mu 'CreatePoint' ([double[]]@([double]$p[0], [double]$p[1], [double]$p[2]))
        $v = X $mu 'CreateVector' ([double[]]@([double]$p[3], [double]$p[4], [double]$p[5]))
        foreach ($t in $steps) { $pt = X $pt 'MultiplyTransform' $t; $v = X $v 'MultiplyTransform' $t }
        $a = X $pt 'ArrayData'; $b = X $v 'ArrayData'
        $q = @($a[0], $a[1], $a[2], $b[0], $b[1], $b[2]) + @($p | Select-Object -Skip 6)
    }
    @{ name = $name; p = $q }
}

# One mate feature to a record, or $null when the feature is not a mate. $ctx is $null for the top
# assembly's own mates, else the flexible sub-assembly they were read in (see Move-ToTop).
function Read-Mate($feat, $ctx) {
    $m = Try-X $feat 'GetSpecificFeature2'
    if ($null -eq $m) { return $null }
    $typeId = Try-X $m 'Type'
    if ($null -eq $typeId) { return $null }
    $count = Try-X $m 'GetMateEntityCount'
    if ($null -eq $count) { return $null }
    $typeName = X $feat 'GetTypeName2'
    $isAngle = $typeName -match 'Angle'

    $entities = @()
    for ($i = 0; $i -lt [int]$count; $i++) {
        $e = Try-X $m 'MateEntity' $i
        if ($null -eq $e) { continue }
        $owner = $null
        $rc = Try-X $e 'ReferenceComponent'
        if ($null -ne $rc) { $owner = Try-X $rc 'Name2' }
        $kindId = Try-X $e 'ReferenceType2'
        if ($null -eq $kindId) { $kindId = -1 }
        $kind = if ($kinds.ContainsKey([int]$kindId)) { $kinds[[int]$kindId] } else { 'other' }
        $p = Try-X $e 'EntityParams'
        # ReferenceType2 can't be trusted on its own: on some assemblies it answers 2 for flat faces
        # and cylinders alike, and 4 for reference planes. The older ReferenceType matched the real
        # faces every time (0 point, 2 axis or round edge, 3 plane, 4 cylinder), and the face or edge
        # itself, when SOLIDWORKS gives it, settles it.
        $old = Try-X $e 'ReferenceType'
        $round = ($null -ne $p -and $p.Count -ge 7 -and [double]$p[6] -gt 0)
        switch ($old) {
            0 { $kind = 'point' }
            2 { $kind = if ($round) { 'circle' } else { 'line' } }
            3 { $kind = 'plane' }
            4 { $kind = 'cylinder' }
        }
        $ref = Try-X $e 'Reference'
        $surf = Try-X $ref 'GetSurface'
        if ($null -ne $surf) {
            if (Try-X $surf 'IsPlane') { $kind = 'plane' }
            elseif (Try-X $surf 'IsCylinder') { $kind = 'cylinder' }
            elseif (Try-X $surf 'IsCone') { $kind = 'cone' }
            elseif (Try-X $surf 'IsSphere') { $kind = 'sphere' }
        } elseif ($null -ne (Try-X $ref 'GetRefPlaneParams')) {
            $kind = 'plane'
        } else {
            $curve = Try-X $ref 'GetCurve'
            if ($null -ne $curve) {
                if (Try-X $curve 'IsCircle') { $kind = 'circle' } elseif (Try-X $curve 'IsLine') { $kind = 'line' }
            }
        }
        $docPath = if ($null -ne $ctx) { $ctx.path } else { $path }
        $lost = ($null -eq $ref -and $null -ne $rc -and (Try-X $rc 'GetPathName') -eq $docPath)
        if ($null -ne $ctx) {
            $moved = Move-ToTop $ctx $rc $p
            if ($null -eq $moved) { $owner = "$($ctx.name)/$owner" } else { $owner = $moved.name; $p = $moved.p }
        }
        $rec = [ordered]@{ component = $owner; kind = $kind; kind_id = [int]$kindId; old_kind_id = $old }
        if ($lost -and $null -ne $p -and $p.Count -ge 6) {
            $others = @($entities | ForEach-Object { $_.component })
            $found = Find-Owner $p $kind $others
            if ($null -ne $found) { $rec.component = $found; $rec.found_by = 'position' } else { $rec.found_by = 'none' }
        }
        if ($null -ne $p -and $p.Count -ge 6) {
            $rec.point = @((To-Mm $p[0]), (To-Mm $p[1]), (To-Mm $p[2]))
            $rec.direction = @((Round-Unit $p[3]), (Round-Unit $p[4]), (Round-Unit $p[5]))
            if ($p.Count -ge 8) { $rec.radius = (To-Mm $p[6]); $rec.radius2 = (To-Mm $p[7]) }
        }
        $entities += $rec
    }

    # Distance or angle, and the limits of a limit mate, in mm or degrees.
    $scale = if ($isAngle) { 180.0 / [math]::PI } else { 1000.0 }
    $value = $null; $min = $null; $max = $null
    try {
        $dd = Try-X $m 'DisplayDimension'
        if ($null -ne $dd) { $value = [math]::Round([double](X (X $dd 'GetDimension2' 0) 'SystemValue') * $scale, 6) }
    } catch { }
    try {
        $hi = [double](X $m 'MaximumVariation')
        $lo = [double](X $m 'MinimumVariation')
        if ($hi -ne $lo) { $max = [math]::Round($hi * $scale, 6); $min = [math]::Round($lo * $scale, 6) }
    } catch { }

    $align = $null
    $a = Try-X $m 'Alignment'
    if ($null -ne $a) { $align = if ($aligns.ContainsKey([int]$a)) { $aligns[[int]$a] } else { "$a" } }

    # What the geometry alone can't say (a gear's ratio, a screw's pitch, ...), from the mate and
    # its feature definition, under the names the viewer reads. Lengths in mm.
    $params = [ordered]@{}
    if ($typeName -match 'Gear|RackPinion|Screw|LinearCoupler|Hinge|Slot|Cam|Path|UniversalJoint|Symmetric|Width|ProfileCenter') {
        $def = Try-X $feat 'GetDefinition'
        $wanted = @(
            @('GearRatioNumerator', 'ratio_numerator', 1.0), @('GearRatioDenominator', 'ratio_denominator', 1.0),
            @('RatioNumerator', 'ratio_numerator', 1.0), @('RatioDenominator', 'ratio_denominator', 1.0),
            @('Ratio', 'ratio', 1.0), @('Reverse', 'reverse', $null), @('Flipped', 'reverse', $null),
            @('DistancePerRevolution', 'distance_per_revolution', 1000.0), @('Distance', 'distance_per_revolution', 1000.0),
            @('RevolutionsPerDistance', 'revolutions_per_distance', 0.001), @('Revolutions', 'revolutions_per_distance', 0.001),
            @('PinionPitchDiameter', 'pitch_diameter', 1000.0), @('PitchDiameter', 'pitch_diameter', 1000.0),
            @('LockRotation', 'lock_rotation', $null), @('Constraint', 'constraint', 1.0))
        foreach ($src in @($m, $def)) {
            if ($null -eq $src) { continue }
            foreach ($w in $wanted) {
                if ($params.Contains($w[1])) { continue }
                $v = Try-X $src $w[0]
                if ($null -eq $v) { continue }
                if ($v -is [bool]) { $params[$w[1]] = $v }
                elseif ($null -ne $w[2]) { try { $params[$w[1]] = [math]::Round([double]$v * $w[2], 9) } catch { } }
                else { $params[$w[1]] = [bool]$v }
            }
        }
    }

    $mateName = X $feat 'Name'
    if ($null -ne $ctx) { $mateName = "$mateName ($($ctx.name))" }
    [ordered]@{
        name       = $mateName
        type       = $typeName
        type_id    = [int]$typeId
        alignment  = $align
        suppressed = [bool](Try-X $feat 'IsSuppressed')
        value      = $value
        min        = $min
        max        = $max
        params     = $params
        entities   = $entities
    }
}

# The Mates folder, and any folders the user made inside it.
$mates = New-Object System.Collections.ArrayList
function Walk-Mates($parent, $ctx) {
    $f = X $parent 'GetFirstSubFeature'
    while ($null -ne $f) {
        $rec = $null
        try { $rec = Read-Mate $f $ctx } catch { }
        if ($null -ne $rec) { [void]$mates.Add($rec) }
        elseif ((X $f 'GetTypeName2') -eq 'FtrFolder') { Walk-Mates $f $ctx }
        $f = X $f 'GetNextSubFeature'
    }
}
function Walk-Doc($d, $ctx) {
    $feat = X $d 'FirstFeature'
    while ($null -ne $feat) {
        if ((X $feat 'GetTypeName2') -eq 'MateGroup') { Walk-Mates $feat $ctx }
        $feat = X $feat 'GetNextFeature'
    }
}
Walk-Doc $doc $null
# The mates inside each flexible sub-assembly whose parts can move in the top assembly: one that
# sits in a rigid sub-assembly moves as part of that block, so its mates change nothing.
$flex = @{}
foreach ($c in $components) { if ($c.flexible) { $flex[$c.name] = $true } }
foreach ($c in $components) {
    if (-not $c.flexible -or $c.suppressed) { continue }
    $parts = $c.name -split '/'
    $free = $true
    for ($i = 1; $i -lt $parts.Count; $i++) { if (-not $flex[($parts[0..($i - 1)] -join '/')]) { $free = $false } }
    if (-not $free) { continue }
    $comp = $byName[$c.name]
    $subDoc = Try-X $comp 'GetModelDoc2'
    if ($null -eq $subDoc) { Write-Host "  (couldn't open $($c.name)'s own mates)" -ForegroundColor Yellow; continue }
    Write-Host "  flexible: $($c.name)"
    Walk-Doc $subDoc @{ name = $c.name; path = (X $subDoc 'GetPathName'); comp = $comp }
}

$result = [ordered]@{
    format     = 'pdfcraft-mates'
    version    = 1
    source     = "SOLIDWORKS $(Try-X $sw 'RevisionNumber')"
    assembly   = [IO.Path]::GetFileNameWithoutExtension($path)
    units      = 'mm, degrees'
    components = @($components)
    mates      = @($mates)
}

if (-not $Out) { $Out = [IO.Path]::ChangeExtension($path, '.mates.json') }
$json = $result | ConvertTo-Json -Depth 10
[IO.File]::WriteAllText($Out, $json, (New-Object System.Text.UTF8Encoding($false)))

Write-Host ""
Write-Host "$($components.Count) components and $($mates.Count) mates written to:" -ForegroundColor Green
Write-Host "  $Out"
Write-Host ""
$mates | Group-Object { $_.type } | Sort-Object Count -Descending |
    ForEach-Object { Write-Host ("  {0,4}  {1}" -f $_.Count, $_.Name) }
