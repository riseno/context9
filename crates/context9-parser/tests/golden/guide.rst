.. _guide:

==============
 Router Guide
==============

The router maps each request to a handler. See :ref:`the install notes <install>`
and call :func:`router.route` with a path, or use ``Router.new()`` directly.

.. toctree::
   :maxdepth: 2

   install
   api

Installation
============

.. _install:

Install the package with pip before you write any routes::

    pip install router
    router --version

.. code-block:: python
   :linenos:

   from router import Router

   app = Router()

.. note::

   The router is not thread safe; create one per worker process.

.. warning:: Never route untrusted paths without validation.

.. versionadded:: 2.0
   Routes may carry a name.

.. literalinclude:: ../examples/a.py
   :language: python

.. automodule:: router.core
   :members:

.. image:: diagram.png
   :alt: A diagram

.. only:: html

   This text is only in the HTML build and must not appear.

.. this is a comment
   that spans lines and must not appear.

Routing
-------

Use :meth:`~router.Router.add` to register a handler for a path.

.. sourcecode:: rust

   router.add("/", home);

.. tip::

   Name your routes so you can build URLs from them.

Advanced
~~~~~~~~

.. code:: js

   router.get('/a', a);

.. hlist::

   Unknown directives keep their body as readable text here.
