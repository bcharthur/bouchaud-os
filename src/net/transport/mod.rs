//! Couche transport (OSI L4) : TCP (flux fiable) et UDP (datagrammes).
pub mod fermees;
pub mod reception;
pub mod retransmission;
pub mod tcp;
pub mod udp;
pub mod smol_device;
pub mod smol_tcp;
