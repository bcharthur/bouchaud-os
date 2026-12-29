// BOUCHAUD_SMP4_DEADLOCK_FIX
//! IDT partagee en contenu, chargee separement sur chaque CPU.

use x86_64::structures::idt::{
    InterruptDescriptorTable, InterruptStackFrame, PageFaultErrorCode,
};
use core::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use crate::arch::x86_64::{gdt, ports, smp, usermode};
use crate::arch::x86_64::interrupts::{PIC_1_OFFSET, PIC_2_OFFSET};

/// Decisions pures sur les vecteurs imprevus, verifiables sur l'hote.
pub mod politique_vecteurs;
use crate::arch::x86_64::interrupts::{notify_end_of_interrupt, InterruptIndex};
use crate::drivers::{keyboard, mouse};
use crate::kernel::{dmesg, timer};
use crate::serial_println;

static mut IDT: InterruptDescriptorTable = InterruptDescriptorTable::new();
static mut READY: bool = false;

pub fn state() -> &'static str {
    if unsafe { READY } {
        "initialisee (exceptions + IRQ BSP + IPI SMP)"
    } else {
        "non chargee"
    }
}

pub fn init() {
    unsafe {
        IDT.breakpoint.set_handler_fn(breakpoint_handler);
        IDT.double_fault
            .set_handler_fn(double_fault_handler)
            .set_stack_index(gdt::DOUBLE_FAULT_IST_INDEX);
        IDT.page_fault.set_handler_addr(x86_64::VirtAddr::new(bo_pf_entree as usize as u64));
        // BOUCHAUD_RELEVE_NMI_V1 : releve du cadre interrompu, rien d'autre.
        IDT.non_maskable_interrupt
            .set_handler_fn(nmi_handler)
            .set_stack_index(gdt::NMI_IST_INDEX);
        IDT.general_protection_fault.set_handler_fn(general_protection_handler);
        IDT.invalid_opcode.set_handler_addr(x86_64::VirtAddr::new(bo_ud_entree as usize as u64));
        IDT.divide_error.set_handler_fn(divide_error_handler);
        IDT.stack_segment_fault.set_handler_fn(stack_segment_handler);
        IDT[InterruptIndex::Timer.as_usize()].set_handler_addr(x86_64::VirtAddr::new(bo_minuteur_entree as usize as u64));
        IDT[InterruptIndex::Keyboard.as_usize()].set_handler_fn(keyboard_interrupt_handler);
        IDT[InterruptIndex::Mouse.as_usize()].set_handler_fn(mouse_interrupt_handler);
        IDT[InterruptIndex::AtaPrimary.as_usize()].set_handler_fn(ata_primary_handler);
        IDT[smp::RESCHEDULE_VECTOR as usize].set_handler_addr(x86_64::VirtAddr::new(bo_replanifie_entree as usize as u64));
        IDT[smp::PANIC_STOP_VECTOR as usize].set_handler_fn(panic_stop_handler);
        IDT[smp::TLB_SHOOTDOWN_VECTOR as usize].set_handler_fn(tlb_shootdown_interrupt_handler);
        // BOUCHAUD_VIRTIO_GPU_IRQ_V1 : achevements virtio-gpu (MSI-X vers le LAPIC).
        IDT[crate::drivers::virtio_gpu_irq::VECTEUR as usize].set_handler_fn(virtio_gpu_interrupt_handler);
        // Les vecteurs qu'un x86 physique produit sans qu'on les demande :
        // #NP (porte absente), les deux parasites du 8259 et celui du LAPIC.
        // Voir `idt/imprevus.rs` pour ce que leur absence coutait.
        installe_vecteurs_imprevus(&mut *core::ptr::addr_of_mut!(IDT));
        IDT.load();
        READY = true;
    }
    dmesg::log("idt: IDT chargee (exceptions + IRQ + IPI reschedule/TLB SMP-NG2)");
}

pub fn load_ap() {
    unsafe { IDT.load(); }
}

pub fn trigger_breakpoint() {
    x86_64::instructions::interrupts::int3();
}


// BOUCHAUD_DEEP_FRAGMENTATION_V11A
// Exceptions, fautes et TLB restent dans le même module Rust `idt`,
// mais vivent désormais dans un fragment dédié.
include!("idt/exceptions.rs");

// BOUCHAUD_IDT_VECTEURS_IMPREVUS_V1
// #NP, parasites PIC/LAPIC : ce que le processeur produit sans qu'on demande.
include!("idt/imprevus.rs");

// BOUCHAUD_PREEMPT_IRQ_V8
//
// Hard-IRQ scheduling is physically separated from the rest of the IDT while
// remaining in this exact Rust module. No public path changes.
include!("idt/preemption.rs");
include!("idt/timer.rs");
include!("idt/reschedule.rs");
include!("idt/signaux.rs");

// IRQ périphériques fragmentées par responsabilité.
include!("idt/keyboard.rs");
include!("idt/storage.rs");
include!("idt/mouse.rs");
include!("idt/virtio_gpu.rs");
