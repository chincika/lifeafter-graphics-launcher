param(
 [Parameter(Mandatory=$true)][ValidatePattern('^5\.\d+\.\d+$')][string]$Version,
 [Parameter(Mandatory=$true)][string]$Executable,
 [Parameter(Mandatory=$true)][string]$Assets,
 [Parameter(Mandatory=$true)][string]$OutputDirectory,
 [string]$NsisExe='E:\Work\一键启动\work\electron-builder-cache\nsis-3.0.4.1\nsis-3.0.4.1-1mx3n\Bin\makensis.exe',
 [string]$FixtureRoot='',
 [string]$ExpectedExecutableSHA256='',
 [string]$InjectFailureAfter=''
)
$ErrorActionPreference='Stop'
if(!$FixtureRoot -and $InjectFailureAfter){throw 'Fault injection only in isolated fixture'}
if($FixtureRoot -and $FixtureRoot -notlike 'E:\Work\一键启动\临时文件\2026-12-30\V5-release-2141\安装演练\*'){throw 'Unsafe fixture root'}
if(!(Test-Path -LiteralPath $Executable -PathType Leaf)){throw 'Missing executable'}
if(!$FixtureRoot -and $ExpectedExecutableSHA256 -notmatch '^[a-fA-F0-9]{64}$'){throw 'A verified final executable SHA-256 is required for production-format setup'}
if($ExpectedExecutableSHA256 -and (Get-FileHash -LiteralPath $Executable -Algorithm SHA256).Hash -ne $ExpectedExecutableSHA256){throw 'Input executable does not match expected final SHA-256'}
if(!$FixtureRoot -and $env:LA5_RELEASE_VERSION -cne $Version){throw 'Build native app first with LA5_RELEASE_VERSION set to installer version, and LA5_BUILD_PORTABLE unset'}
if(!$FixtureRoot -and $env:LA5_BUILD_PORTABLE){throw 'Portable build cannot be used in installed setup'}
$work='E:\Work\一键启动\临时文件\2026-12-30\V5-release-2141\temp\setup-'+[Guid]::NewGuid().ToString('N')
$payload=Join-Path $work 'payload'
[IO.Directory]::CreateDirectory($payload)|Out-Null
[IO.Directory]::CreateDirectory($OutputDirectory)|Out-Null
$env:TEMP=$env:TMP=$work
$names=@('app-icon.png','app.ico','installed-background.png','support-coffee.png','LICENSE.txt','media-tools')
Copy-Item -LiteralPath $Executable -Destination (Join-Path $payload '明日之后画质启动器.exe')
if($ExpectedExecutableSHA256 -and (Get-FileHash -LiteralPath (Join-Path $payload '明日之后画质启动器.exe') -Algorithm SHA256).Hash -ne $ExpectedExecutableSHA256){throw 'Copied payload does not match expected executable SHA-256'}
foreach($n in $names){Copy-Item -LiteralPath (Join-Path $Assets $n) -Destination (Join-Path $payload $n) -Recurse}
# Only the three fixed Falcon assets; never copy diagnostic samples, configuration or other tools.
$falconSrc=Join-Path $Assets 'tools\falcon'
$falconDst=Join-Path $payload 'tools\falcon'
[IO.Directory]::CreateDirectory($falconDst)|Out-Null
$engineSHA=(Get-Content -LiteralPath (Join-Path $PSScriptRoot '..\src\falcon-engine.sha256') -Raw).Trim()
$wgcSHA=(Get-Content -LiteralPath (Join-Path $PSScriptRoot '..\src\falcon-wgc.sha256') -Raw).Trim()
$requiredFalcon=@{'falcon-engine.exe'=$engineSHA;'falcon-wgc.exe'=$wgcSHA;'THIRD-PARTY-NOTICES.txt'=''}
foreach($filename in $requiredFalcon.Keys){$p=Join-Path $falconSrc $filename;$expected=$requiredFalcon[$filename]
 if(!(Test-Path -LiteralPath $p -PathType Leaf)){throw "Missing Falcon asset: $filename"}
 if($expected -and ($expected -notmatch '^[a-fA-F0-9]{64}$' -or (Get-FileHash -LiteralPath $p).Hash -ne $expected)){throw "Unexpected Falcon binary: $filename"}
 Copy-Item -LiteralPath $p -Destination (Join-Path $falconDst $filename)
}
$notice=Join-Path $Assets 'third-party-notices'
if(!(Test-Path -LiteralPath $notice)){$notice=Join-Path $Assets '第三方许可与声明'}
Copy-Item -LiteralPath $notice -Destination (Join-Path $payload 'third-party-notices') -Recurse
Copy-Item -LiteralPath "$PSScriptRoot\maintain-v5.ps1" -Destination $payload
Copy-Item -LiteralPath "$PSScriptRoot\setup.nsi","$PSScriptRoot\maintain-v5.ps1" -Destination $work
$files=@(Get-ChildItem -LiteralPath $payload -File -Recurse|Sort-Object FullName|ForEach-Object{
  @{path=$_.FullName.Substring($payload.Length+1);sha256=(Get-FileHash -LiteralPath $_.FullName -Algorithm SHA256).Hash.ToLowerInvariant()}
})
$cfg=@{product='org.lifeafter.graphicslauncher';version=$Version;exeSHA256=(Get-FileHash -LiteralPath (Join-Path $payload '明日之后画质启动器.exe')).Hash.ToLowerInvariant();files=$files}
if($FixtureRoot){$cfg.fixtureRoot=[IO.Path]::GetFullPath($FixtureRoot);$cfg.fixtureRegistry=[IO.Path]::Combine([IO.Path]::GetDirectoryName($cfg.fixtureRoot),'fixture-registry.json');if($InjectFailureAfter){$cfg.injectFailureAfter=$InjectFailureAfter}}
$name=if($FixtureRoot){"Fixture-Setup-$Version.exe"}else{"LifeAfterLauncher-Setup-$Version.exe"}
[IO.File]::WriteAllText((Join-Path $payload 'install-contract.json'),($cfg|ConvertTo-Json -Depth 5 -Compress),[Text.UTF8Encoding]::new($false))
$artifact=Join-Path $work $name
$defines=@("/DVERSION=$Version","/DOUTFILE=$artifact","/DPAYLOAD=$payload","/DMAINTAIN=$work\maintain-v5.ps1")
if($FixtureRoot){$defines+=@('/DFIXTURE=1')}
$compileLog=Join-Path $OutputDirectory "makensis-$Version.log"
& $NsisExe /V3 @defines "$work\setup.nsi" 2>&1|Tee-Object -FilePath $compileLog|Out-Host
if($LASTEXITCODE -ne 0 -or !(Test-Path -LiteralPath $artifact -PathType Leaf)){throw "NSIS compile error: $LASTEXITCODE"}
$out=Join-Path $OutputDirectory $name
if(Test-Path -LiteralPath $out){throw "Output already exists: $out"}
Copy-Item -LiteralPath $artifact -Destination $out
$log=@("Artifact: $out",("SHA256: "+(Get-FileHash -LiteralPath $out -Algorithm SHA256).Hash),("Payload SHA256: "+$cfg.exeSHA256),"Build workspace: $work","Fixture: $($cfg.fixtureRoot)","Version: $Version") -join [Environment]::NewLine
[IO.File]::WriteAllText("$out.sha256.txt",$log,[Text.UTF8Encoding]::new($false))
Write-Host $log
