# BOUCHAUD_LAB_PHYSIQUE_V1 -- LECTURE SEULE de la cle LAB, depuis Windows.
#
#   powershell -ExecutionPolicy Bypass -File lit_cle_usb.ps1                 # liste les disques USB
#   powershell -ExecutionPolicy Bypass -File lit_cle_usb.ps1 -Numero N -Octets 652214272 -Sortie C:\...\cle-relevee.img
#
# Copie les premiers octets d'un disque USB dans un fichier, pour comparer
# ce que le Trigkey a ecrit sur la cle (rapport du prechargeur sur l'ESP,
# compteur META, STATE) a l'image d'origine. Le disque est ouvert en
# FileAccess.Read : AUCUNE ecriture n'est possible par ce script.
# Refuse tout disque qui n'est pas sur le bus USB. A lancer en administrateur
# (l'acces brut a \\.\PhysicalDriveN l'exige).
param(
    [int]$Numero = -1,
    [long]$Octets = 0,
    [string]$Sortie = ""
)
$ErrorActionPreference = "Stop"

$usb = @(Get-Disk | Where-Object { $_.BusType -eq "USB" })
if ($Numero -lt 0) {
    $usb | Format-Table Number, FriendlyName, SerialNumber, Size, PartitionStyle, NumberOfPartitions -AutoSize
    Write-Host "Choisir le numero de la cle LAB (6 partitions GPT), puis relancer avec -Numero N -Octets ... -Sortie ..."
    exit 0
}
$disque = $usb | Where-Object { $_.Number -eq $Numero }
if (-not $disque) { throw "LECTURE_REFUSEE disque $Numero absent ou hors bus USB" }
if ($disque.PartitionStyle -ne "GPT") { throw "LECTURE_REFUSEE disque $Numero non GPT" }
if ($Octets -le 0 -or ($Octets % 512) -ne 0 -or $Octets -gt $disque.Size) { throw "LECTURE_REFUSEE taille invalide" }
if (-not $Sortie) { throw "LECTURE_REFUSEE -Sortie absent" }

Write-Host "LECTURE disque=$Numero '$($disque.FriendlyName)' serie=$($disque.SerialNumber) octets=$Octets -> $Sortie"
$source = [System.IO.FileStream]::new("\\.\PhysicalDrive$Numero", [System.IO.FileMode]::Open,
    [System.IO.FileAccess]::Read, [System.IO.FileShare]::ReadWrite)
$dest = [System.IO.File]::Create($Sortie)
try {
    $tampon = New-Object byte[] (4MB)
    $reste = $Octets
    while ($reste -gt 0) {
        $n = $source.Read($tampon, 0, [int][Math]::Min($tampon.Length, $reste))
        if ($n -le 0) { throw "LECTURE_INCOMPLETE reste=$reste" }
        $dest.Write($tampon, 0, $n)
        $reste -= $n
    }
} finally {
    $dest.Close()
    $source.Close()
}
Write-Host "LECTURE_OK $Sortie"
