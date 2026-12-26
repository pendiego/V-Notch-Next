param([string]$Out)
Add-Type -AssemblyName System.Windows.Forms
$f = New-Object Windows.Forms.Form
$f.FormBorderStyle = 'None'; $f.StartPosition = 'Manual'; $f.TopMost = $true
$f.Bounds = New-Object Drawing.Rectangle 380, 40, 260, 120
$script:n = 0; '0' | Out-File $Out
$f.Add_MouseDown({ $script:n++; "$script:n" | Out-File $Out })
$t = New-Object Windows.Forms.Timer; $t.Interval = 50; $t.Add_Tick({ $f.TopMost = $false; $f.TopMost = $true }); $t.Start()
[Windows.Forms.Application]::Run($f)
