# Vagrant config for demonstrating fapolicy analyzer

Run `vagrant up` in a directory containing a `Vagrantfile`. The
[demo playbook](../demo/README.md) provisions the Python GTK 3 application.
For the Rust GTK4 source preview, see [BUILD.md](../../BUILD.md).

### notes
- for virtualbox playbook support you will need ansible installed
  - `pip install -r requirements.txt`
- for virtualbox install you will need the vagrant plugin for the guest additions
  - `vagrant plugin install vagrant-vbguest`
- if using virtualbox and the guest additions keep reinstalled on every restart update plugins
  - `vagrant plugin update` 
