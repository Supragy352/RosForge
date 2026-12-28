from setuptools import setup

package_name = 'py_demo'

setup(
    name=package_name,
    version='0.2.0',
    packages=[package_name],
    data_files=[('share/' + package_name, ['package.xml'])],
    install_requires=['setuptools'],
    entry_points={
        'console_scripts': [
            'talker = py_demo.talker:main',
        ],
    },
)
