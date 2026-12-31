// Un faux portable pour `banc_portable.py` : batterie, chargeur, capot. Ses
// mesures sont dans la memoire d'une carte ivshmem, donc dans un fichier que le
// banc ecrit pendant que le systeme tourne.
//   iasl -p portable portable.asl
DefinitionBlock ("", "SSDT", 2, "BOUCH", "PORTABLE", 1)
{
    External (\_SB.PCI0, DeviceObj)
    Scope (\_SB.PCI0)
    {
        Device (SHM0)
        {
            Name (_ADR, 0x00100000)
            OperationRegion (CFG0, PCI_Config, 0x18, 8)
            Field (CFG0, DWordAcc, NoLock, Preserve) { BARL, 32, BARH, 32 }
            // La memoire de la carte, 32 Kio plus loin : aucun controleur n'y repond.
            Method (_CRS, 0, Serialized)
            {
                Name (MEM0, ResourceTemplate () { Memory32Fixed (ReadWrite, 0, 0x1000, BASE) })
                CreateDWordField (MEM0, BASE._BAS, ADRS)
                ADRS = (BARL & 0xFFFFFFF0) + 0x8000
                Return (MEM0)
            }
            // L'adresse n'est connue qu'une fois la carte configuree.
            Method (LIT, 1, Serialized)
            {
                Local0 = (BARL & 0xFFFFFFF0) | (BARH << 32)
                OperationRegion (MES0, SystemMemory, Local0, 0x40)
                Field (MES0, DWordAcc, NoLock, Preserve) { ETAT, 32, DEBI, 32, REST, 32, TENS, 32, SECT, 32, CAPO, 32, LOGE, 32 }
                Switch (ToInteger (Arg0))
                {
                    Case (0) { Return (Package () { ETAT, DEBI, REST, TENS }) }
                    Case (1) { Return (SECT) }
                    Case (2) { Return (CAPO) }
                    Default { Return (LOGE) }
                }
            }
        }
    }
    Scope (\_SB)
    {
        Device (BAT0)
        {
            Name (_HID, EisaId ("PNP0C0A"))
            Method (_STA) { If (\_SB.PCI0.SHM0.LIT (3)) { Return (0x1F) } Return (0x0F) }
            Method (_BIF) { Return (Package () { 0, 60000, 50000, 1, 11400, 5000, 2500, 1, 1, "BANC", "1", "LION", "BOUCHAUD" }) }
            Method (_BST) { Return (\_SB.PCI0.SHM0.LIT (0)) }
        }
        Device (AC0) { Name (_HID, "ACPI0003") Method (_PSR) { Return (\_SB.PCI0.SHM0.LIT (1)) } }
        Device (TPD0)
        {
            Name (_HID, "BANC0001")
            Name (_CID, "PNP0C50")
            Name (_CRS, ResourceTemplate () { I2cSerialBusV2 (0x0015, ControllerInitiated, 400000, AddressingMode7Bit, "\\_SB.PCI0.SHM0", 0, ResourceConsumer,,) })
            Method (_DSM, 4) { If (Arg2 == 1) { Return (0x20) } Return (Buffer () { 3 }) }
        }
        Device (LID0) { Name (_HID, EisaId ("PNP0C0D")) Method (_LID) { Return (\_SB.PCI0.SHM0.LIT (2)) } }
    }
}
