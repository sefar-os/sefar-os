# The vision of Open OS

*Written when the project began, under its first name, Open OS. It is Sefar OS today. What the system is now is in the [README](../README.md).*

**A very secure server operating system for AI agents.**

## The problem

AI agents now carry out real commands: they read files and delete them, use the network, send and pay. But they run on systems designed 50 years ago for human users. Rights there are built on "the user", not on "a clever program that a text on a web page may fool". So security is patched on from outside today, with containers and allow lists inside every app.

## The idea

In Open OS **the kernel itself** enforces an agent's limits:

- **The model proposes, the kernel decides.** The model, on the computer or behind an API, does not touch the system. It only sends text, and the agent's program acts through system calls that all pass the permission checks.
- **An identity and rights for each agent and each task:** a certain folder, a certain site, a limited time, and nothing else.
- **A person approves dangerous actions**, and the kernel enforces the approval, so an agent that was fooled or broken into cannot get round it.
- **Untrusted data gives no rights:** text that comes from the internet stays data, not commands.
- **Every action is recorded and can be undone:** a digitally signed log, and a snapshot before each change.

## The principles

1. **Security before ease.** Where the two disagree, security wins.
2. **The least rights possible.** A program has only what it was given in so many words.
3. **Little code, which can be reviewed.** Every line in the kernel may be attacked.
4. **Everything is tested by machine.** No stage follows before the tests of the one before pass in CI.
5. **Honesty.** We do not promise a system that "cannot be broken into", but one that is hard to break into, and where the damage does not spread if a part of it is.

## What Open OS is not

- Not a replacement for Linux or Windows on desktop computers.
- Not a general system for all servers. It is for services and AI agents that need high security.

## Who it is for

- **Organisations** that want to run AI agents without fearing for their data.
- **Researchers** in the security of operating systems and AI.
- **Students** who want a whole system that can be understood and is tested.
