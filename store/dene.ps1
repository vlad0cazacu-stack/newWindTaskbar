# Paketi deneme sertifikasıyla imzalar, kurar, açar ve kaldırır. Yalnızca GitHub'ın
# geçici makinesi içindir: sertifikayı o makinenin güvenilenler listesine ekler.
$ErrorActionPreference = 'Stop'
# Hata, çalışma sayfasında oturum açmadan da okunabilsin.
trap { Write-Host "::error title=Paket::$("$_" -replace '\s+', ' ')"; exit 1 }
if ($env:GITHUB_ACTIONS -ne 'true') { throw 'Bu betik yalnızca GitHub Actions içindir.' }
function Say($text) { Write-Host "::notice title=Paket::$text" }
$sdk = (Get-ChildItem 'C:\Program Files (x86)\Windows Kits\10\bin\10.*\x64\signtool.exe' | Sort-Object FullName | Select-Object -Last 1).FullName
$cert = New-SelfSignedCertificate -Type Custom -Subject 'CN=mWT Deneme' -KeyUsage DigitalSignature -CertStoreLocation Cert:\CurrentUser\My -TextExtension @('2.5.29.37={text}1.3.6.1.5.5.7.3.3', '2.5.29.19={text}')
Export-Certificate -Cert $cert -FilePath target\store\deneme.cer | Out-Null
Say 'sertifika hazır'
Import-Certificate -FilePath target\store\deneme.cer -CertStoreLocation Cert:\LocalMachine\TrustedPeople | Out-Null
Copy-Item target\store\mwt.msix target\store\deneme.msix
& $sdk sign /fd SHA256 /sha1 $cert.Thumbprint target\store\deneme.msix
if ($LASTEXITCODE) { throw 'imzalanamadı' }
Say 'imzalandı'
Add-AppxPackage target\store\deneme.msix
$package = Get-AppxPackage mWT.Deneme
Say "kuruldu: $($package.PackageFullName)"
try {
    # Açılışta başlama seçilmiş gibi açılır; Windows'un başlangıç görevi gerçekten açılmalı.
    New-Item -ItemType Directory -Force "$env:USERPROFILE\.mwt" | Out-Null
    Set-Content "$env:USERPROFILE\.mwt\config.toml" 'start_with_windows = true' -Encoding ascii
    Start-Process "shell:AppsFolder\$($package.PackageFamilyName)!mWT"
    Start-Sleep 20
    $running = @(Get-Process mwt -ErrorAction SilentlyContinue)
    Say "çalışan süreç: $($running.Count), yol: $($running[0].Path)"
    $home_ = "$env:USERPROFILE\.mwt"
    Say "klasör: $((Get-ChildItem $home_ -ErrorAction SilentlyContinue).Name -join ', ')"
    Get-ChildItem $home_ -Filter *.log -ErrorAction SilentlyContinue | ForEach-Object { Get-Content $_.FullName -Encoding utf8 -Tail 12 } | ForEach-Object { Say "günlük: $_" }
    $run = (Get-ItemProperty 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run' -ErrorAction SilentlyContinue).mWT
    $task = @(Get-ScheduledTask -ErrorAction SilentlyContinue | Where-Object TaskName -like 'mWT*').Count
    $state = Get-ChildItem "HKCU:\Software\Classes\Local Settings\Software\Microsoft\Windows\CurrentVersion\AppModel\SystemAppData\$($package.PackageFamilyName)" -ErrorAction SilentlyContinue | ForEach-Object { "$($_.PSChildName) durum $($_.GetValue('State'))" }
    Say "Run kaydı: '$run', görev: $task, başlangıç: $($state -join '; ')"
    if ($running.Count -lt 1) { throw 'mWT paketten açılmadı' }
    if ($run -or $task) { throw 'Paket dışına açılış kaydı bırakıldı' }
} finally {
    Stop-Process -Name mwt -Force -ErrorAction SilentlyContinue
    Remove-AppxPackage $package.PackageFullName
}
Say "kaldırıldı: $(-not (Get-AppxPackage mWT.Deneme))"
