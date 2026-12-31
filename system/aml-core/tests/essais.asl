// Le programme d'essai de `essais.rs`. `essais.aml` en est la compilation :
//   iasl -oa -p essais essais.asl
DefinitionBlock ("", "DSDT", 2, "BOUCH", "ESSAIS", 1)
{
    OperationRegion (RAM0, SystemMemory, 0x1000, 0x100)
    Field (RAM0, ByteAcc, NoLock, Preserve) { A008, 8, B004, 4, C012, 12, Offset (0x10), D032, 32, E128, 128 }
    OperationRegion (IO70, SystemIO, 0x70, 2)
    Field (IO70, ByteAcc, NoLock, Preserve) { IDX_, 8, DAT_, 8 }
    IndexField (IDX_, DAT_, ByteAcc, NoLock, Preserve) { Offset (4), IX04, 8, IX05, 16 }
    Scope (\_SB)
    {
        Name (PAIR, Package () { 1, "deux", Buffer () { 3, 4, 5 } })
        Device (PCI0)
        {
            Name (_HID, EisaId ("PNP0A08"))
            Name (_BBN, 0)
            Device (BRG0)
            {
                Name (_ADR, 0x001C0002)
                Device (CART)
                {
                    Name (_ADR, 0)
                    OperationRegion (CFG0, PCI_Config, 0x40, 4)
                    Field (CFG0, DWordAcc, NoLock, Preserve) { REGC, 32 }
                }
            }
        }
        Device (EC0)
        {
            Name (_HID, EisaId ("PNP0C09"))
            Name (PRET, 0)
            Method (_REG, 2) { If (LEqual (Arg0, 3)) { Store (Arg1, PRET) } }
            OperationRegion (ECR, EmbeddedControl, 0, 0xFF)
            Field (ECR, ByteAcc, Lock, Preserve) { Offset (0x10), BTST, 8, BRAT, 16, BCAP, 16, BVOL, 16, LIDO, 1 }
            Mutex (ECMX, 0)
        }
        Device (BAT0)
        {
            Name (_HID, EisaId ("PNP0C0A"))
            Name (_UID, 1)
            Method (_STA) { If (^^EC0.PRET) { Return (0x1F) } Return (0) }
            Name (BIFP, Package (13) { 1, 5000, 4500, 1, 11400, 500, 200, 10, 10, "MODELE", "0001", "LION", "FAB" })
            Name (BSTP, Package (4) { 0, 0, 0, 0 })
            Method (_BIF) { Return (BIFP) }
            Method (_BST)
            {
                Acquire (^^EC0.ECMX, 0xFFFF)
                Store (^^EC0.BTST, Index (BSTP, 0))
                Store (^^EC0.BRAT, Index (BSTP, 1))
                Store (^^EC0.BCAP, Local0)
                Store (Local0, Index (BSTP, 2))
                Store (^^EC0.BVOL, Index (BSTP, 3))
                Release (^^EC0.ECMX)
                Return (BSTP)
            }
        }
        Device (LID0) { Name (_HID, EisaId ("PNP0C0D")) Method (_LID) { Return (^^EC0.LIDO) } }
        Device (TPD0)
        {
            Name (_HID, "ELAN0001")
            Name (_CID, "PNP0C50")
            Name (SBFB, ResourceTemplate () { I2cSerialBusV2 (0x0015, ControllerInitiated, 0x00061A80, AddressingMode7Bit, "\\_SB.PCI0", 0, ResourceConsumer,,) })
            Method (_CRS, 0, Serialized)
            {
                Name (SBFI, ResourceTemplate () { Interrupt (ResourceConsumer, Level, ActiveLow, ExclusiveAndWake,,,) { 0x21 } })
                Return (ConcatenateResTemplate (SBFB, SBFI))
            }
            Method (_DSM, 4)
            {
                If (LEqual (Arg0, ToUUID ("3cdff6f7-4267-4555-ad05-b30a3d8938de")))
                {
                    If (LEqual (Arg2, Zero)) { Return (Buffer () { 3 }) }
                    If (LEqual (Arg2, One)) { Return (0x20) }
                }
                Return (Buffer () { 0 })
            }
        }
    }
    Method (FACT, 1) { If (LLessEqual (Arg0, 1)) { Return (1) } Return (Multiply (Arg0, FACT (Subtract (Arg0, 1)))) }
    Method (BOUC)
    {
        Store (0, Local0)
        Store (0, Local1)
        While (LLess (Local0, 100))
        {
            Increment (Local0)
            If (And (Local0, 1)) { Continue }
            If (LGreater (Local0, 50)) { Break }
            Add (Local1, Local0, Local1)
        }
        Return (Local1)
    }
    Method (FINI) { While (One) { } }
    Method (SANS) { Return (SANS ()) }
    Method (TAMP)
    {
        Name (TMP0, Buffer (8) { })
        CreateWordField (TMP0, 2, MOT0)
        CreateField (TMP0, 36, 8, BITS)
        Store (0xBEEF, MOT0)
        Store (0xAB, BITS)
        Store (0x11, Index (TMP0, 0))
        Return (TMP0)
    }
    Method (CHOI, 1, Serialized)
    {
        Switch (ToInteger (Arg0))
        {
            Case (1) { Return ("un") }
            Case (Package () { 2, 3 }) { Return ("peu") }
            Default { Return ("trop") }
        }
        Return ("?")
    }
    Name (GLOB, 0)
    Method (REFS, 0)
    {
        Store (RefOf (GLOB), Local0)
        Store (5, GLOB)
        Return (Add (DerefOf (Local0), DerefOf (Index (DerefOf (Index (\_SB.PAIR, 2)), 1))))
    }
    Method (OSOK) { If (_OSI ("Windows 2015")) { Return (Add (_OSI ("Linux"), 1)) } Return (0) }
    Method (COND) { If (CondRefOf (\ABSE, Local0)) { Return (1) } If (CondRefOf (\GLOB, Local1)) { Return (2) } Return (3) }
    Name (RIEZ, 0)
    Method (DIV0) { Return (Mod (1, RIEZ)) }
    Method (DIVI)
    {
        Divide (17, 5, Local0, Local1)
        Return (Add (Multiply (Local1, 10), Local0))
    }
    Method (TEXT) { Store (0x1F, Local0) Return (Concatenate ("a", Concatenate ("b", ToHexString (Local0)))) }
    Method (PAQN, 0, Serialized) { Name (LOCN, 7) Store (0x42, A008) Return (Package () { LOCN, A008, \_SB.EC0, FACT }) }
    // Trois choses lues sur de vrais portables : une variable designee par
    // reference, un champ aussi grand que sa zone, une condition sur un nom absent.
    Method (REMP, 1) { Store (0x42, Arg0) }
    Method (REFL) { Store (1, Local0) REMP (RefOf (Local0)) Store (Local0, Local1) Store (9, Local0) Return (Add (Multiply (Local0, 0x100), Local1)) }
    OperationRegion (GRND, SystemMemory, 0x100000, 0x40000)
    Field (GRND, ByteAcc, NoLock, Preserve) { TOUT, 0x200000 }
    Method (LTOU) { Return (TOUT) }
    External (\ABSO, IntObj)
    If (LEqual (\ABSO, 1)) { Name (JAMA, 1) } Else { Name (JAMB, 1) }
    Name (APRE, 7)
    Method (AVIS) { Notify (\_SB.BAT0, 0x80) Return (Zero) }
}
