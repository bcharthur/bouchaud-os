//! Task-blocking mutex for process context.

use core::cell::UnsafeCell;
use core::ops::{Deref, DerefMut};
use core::sync::atomic::{AtomicBool, Ordering};

use super::WaitQueue;

pub struct SleepMutex<T: ?Sized> {
    locked: AtomicBool,
    waiters: WaitQueue,
    value: UnsafeCell<T>,
}

unsafe impl<T: ?Sized + Send> Send for SleepMutex<T> {}
unsafe impl<T: ?Sized + Send> Sync for SleepMutex<T> {}

impl<T> SleepMutex<T> {
    pub const fn new(value: T) -> Self {
        Self {
            locked: AtomicBool::new(false),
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
                return SleepMutexGuard { mutex: self, bureau: crate::kernel::task::note_mutex_du_bureau() };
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
            .map(|_| SleepMutexGuard { mutex: self, bureau: crate::kernel::task::note_mutex_du_bureau() })
    }

    pub fn est_tenu(&self) -> bool { self.locked.load(Ordering::Acquire) }

    /// Rend ce verrou a la place de son porteur (BOUCHAUD_BUREAU_RELEVE_V1).
    ///
    /// # Safety
    /// Le porteur est l'appelant, son garde a ete abandonne et ne servira plus.
    pub unsafe fn rend_abandonne(&self) {
        if self.locked.swap(false, Ordering::Release) { self.waiters.wake_one(); }
    }
}

pub struct SleepMutexGuard<'a, T: ?Sized> {
    mutex: &'a SleepMutex<T>,
    /// Pris par le fil du bureau : compte pour sa releve.
    bureau: bool,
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
        if self.bureau { crate::kernel::task::rend_mutex_du_bureau(); }
        self.mutex.locked.store(false, Ordering::Release);
        self.mutex.waiters.wake_one();
    }
}
