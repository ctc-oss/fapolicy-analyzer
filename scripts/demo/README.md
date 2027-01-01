# Scripting a demonstration of the system with Vagrant and Ansible.

The [Vagrant configurations](../vagrant) use this playbook to demonstrate
the packaged Python GTK 3 application. Setting `env=dev` selects the
`develop` role for that application. To build the Rust GTK4 preview, see
[BUILD.md](../../BUILD.md).

The following commands were used to develop the playbook and initial demonstration.

## Up and provision
```
vagrant up
```

## Reprovision (just change the playbook)
```
vagrant up --provision
```

## Use a GitHub release tag
```
analyzer_version=v0.5.3 vagrant up --provision
```

The playbook defaults to `analyzer_version=latest` and uses Copr on
Fedora 37 and later and RHEL 8 and later.

## Use a locally built RPM
```
vagrant scp my.rpm /tmp
vagrant ssh
sudo yum install /tmp/my.rpm
```
