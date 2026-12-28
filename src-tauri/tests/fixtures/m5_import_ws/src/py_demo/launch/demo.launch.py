from launch import LaunchDescription
from launch.actions import IncludeLaunchDescription
from launch_ros.actions import Node


def generate_launch_description():
    return LaunchDescription([
        IncludeLaunchDescription('other.launch.py'),
        Node(package='py_demo', executable='talker', namespace='demo',
             parameters=[{'rate_hz': 5.0}],
             remappings=[('chatter', '/talk')]),
        Node(package='cpp_demo', executable='listener'),
    ])
