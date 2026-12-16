$ErrorActionPreference = "Stop"
$baseline = Get-Content -LiteralPath "before.txt"
$current = Get-Content -LiteralPath "after.txt"
$added = @(Compare-Object -ReferenceObject $baseline -DifferenceObject $current |
    Where-Object SideIndicator -EQ "=>" | Select-Object -ExpandProperty InputObject)
ConvertTo-Json -InputObject $added -Compress
