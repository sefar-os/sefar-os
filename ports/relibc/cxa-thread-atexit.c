// Clang's C++ ABI expects an int. relibc's registration routine returns
// void and either stores the destructor in the current thread or aborts.
typedef void (*Destructor)(void *);
extern void __cxa_thread_atexit_impl(Destructor, void *, void *);

int __cxa_thread_atexit(Destructor destructor, void *object, void *dso) {
    __cxa_thread_atexit_impl(destructor, object, dso);
    return 0;
}
