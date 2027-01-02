#requires -version 5
<####################################################################################################
.SYNOPSIS
  Script to automate git actions
  
.DESCRIPTION
  Compile, then git add/commit/push repo
  
.NOTES
  Author:         lazloh42
  Creation Date:  20270101
  Version:        Purpose/Change
  --------        --------------
  1.0             Intial Creation/Modification of Script

.INPUTS
  <Inputs if any, otherwise state None>
  
.OUTPUTS
  <Outputs if any, otherwise state None - example: Log file stored in C:\Windows\Temp\<name>.log>
  
.PARAMETER <Parameter_Name>
    <Brief description of parameter input required. Repeat this attribute if required>
  
.EXAMPLE
  <Example goes here. Repeat this attribute for more than one example>
  
####################################################################################################>
pushd c:\github\mdir

$response = Read-Host "Enter commit comment: "

cargo build --release
$v = (cargo metadata --no-deps --format-version 1 | ConvertFrom-Json).packages[0].version
Copy-Item target\release\explorer_panels.exe "target\release\explorer_panels_v$v.exe"

git add -A
git commit -m "$response, version: $v"
git push origin master
