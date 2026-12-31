//! Task-blocking mutex for process context.

use core::cell::UnsafeCell;
use core::ops::{Deref, DerefMut};
use core::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use super::WaitQueue;
use crate::kernel::task::{self, Dette};

pub struct SleepMutex<T: ?Sized> {
    locked: AtomicBool,
    /// BOUCHAUD_NOYAU_RELEVE_V1 : le fil qui le tient (0 : aucun).
    porteur: AtomicUsize,
    waiters: WaitQueue,
    value: UnsafeCell<T>,
}

unsafe impl<T: ?Sized + Send> Send for SleepMutex<T> {}
unsafe impl<T: ?Sized + Send> Sync for SleepMutex<T> {}

impl<T> SleepMutex<T> {
    pub const fn new(value: T) -> Self {
        Self {
            locked: AtomicBool::new(false),
            porteur: AtomicUsize::new(0),
            waiters: WaitQueue::new(),
            value: UnsafeCell::new(value),
        }
    }
}

impl<T: ?Sized> SleepMutex<T> {
    pub fn lock(&self) -> SleepMutexGuard<'_, T> {
        debug_assert!(
            crate::arch::x86_64::cpu::interrupts_enabled(),
            "SleepMutex interdit depuis IRQ"
        );
        loop {
            if self
                .locked
                .compare_exchange(false, true, Ordering::Acquire, Ordering::Relaxed)
                .is_ok()
            {
                return self.garde();
            }
            let ticket = self.waiters.ticket();
            if self.locked.load(Ordering::Acquire) {
                self.waiters.wait_noyau(ticket);
            }
        }
    }

    pub fn try_lock(&self) -> Option<SleepMutexGuard<'_, T>> {
        self.locked
            .compare_exchange(false, true, Ordering::Acquire, Ordering::Relaxed)
            .ok()
            .map(|_| self.garde())
    }

    fn garde(&self) -> SleepMutexGuard<'_, T> {
        let dette = Dette::prend();
        self.porteur.store(dette.porteur(), Ordering::Relaxed);
        SleepMutexGuard { mutex: self, _dette: dette }
    }

    /// Le fil appelant le tient-il ?
    pub fn est_a_moi(&self) -> bool {
        let moi = task::moi();
        moi != 0 && self.porteur.load(Ordering::Relaxed) == moi
    }

    /// S'il est au fil appelant, rend ce verrou a la place de son garde.
    ///
    /// # Safety
    /// Ce garde a ete abandonne et ne servira plus.
    pub unsafe fn rend_abandonne(&self) {
        if self.est_a_moi() { self.libere(); }
    }

    fn libere(&self) {
        self.porteur.store(0, Ordering::Relaxed);
        self.locked.store(false, Ordering::Release);
        self.waiters.wake_one();
    }
}

pub struct SleepMutexGuard<'a, T: ?Sized> {
    mutex: &'a SleepMutex<T>,
    _dette: Dette,
}

impl<T: ?Sized> Deref for SleepMutexGuard<'_, T> {
    type Target = T;
    fn deref(&self) -> &T {
        unsafe { &*self.mutex.value.get() }
    }
}

impl<T: ?Sized> DerefMut for SleepMutexGuard<'_, T> {
    fn deref_mut(&mut self) -> &mut T {
        unsafe { &mut *self.mutex.value.get() }
    }
}

impl<T: ?Sized> Drop for SleepMutexGuard<'_, T> {
    fn drop(&mut self) {
        self.mutex.libere();
    }
}
