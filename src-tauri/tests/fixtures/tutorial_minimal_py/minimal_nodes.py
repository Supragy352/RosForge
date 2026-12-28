import rclpy
from rclpy.action import ActionClient, ActionServer
from rclpy.node import Node
from rclpy.qos import (
    DurabilityPolicy,
    HistoryPolicy,
    QoSProfile,
    ReliabilityPolicy,
    qos_profile_sensor_data,
)
from std_msgs.msg import String as StrMsg
import geometry_msgs.msg as gmsg
from example_interfaces.srv import AddTwoInts
from action_tutorials_interfaces.action import Fibonacci


class MinimalTutorialNode(Node):
    def __init__(self):
        super().__init__('minimal_tutorial', namespace='robot1')

        self.declare_parameter('my_parameter', 'world')
        self.declare_parameter('publish_limit', 25)
        self.declare_parameter('scale', -1.25)
        self.declare_parameter('active', True)
        self.declare_parameter('weights', [0.5, 1.5, 2.5])

        self.publisher_ = self.create_publisher(StrMsg, 'topic', 10)
        self.cmd_sub = self.create_subscription(
            gmsg.Twist,
            '/cmd_vel',
            self.on_cmd,
            qos_profile_sensor_data,
        )
        self.latched_pub = self.create_publisher(
            msg_type=StrMsg,
            topic='/status',
            qos_profile=QoSProfile(
                depth=5,
                reliability=ReliabilityPolicy.BEST_EFFORT,
                durability=DurabilityPolicy.TRANSIENT_LOCAL,
                history=HistoryPolicy.KEEP_LAST,
            ),
        )
        self.srv = self.create_service(AddTwoInts, 'add_two_ints', self.on_add)
        self.cli = self.create_client(AddTwoInts, '/remote_add')
        self.act_srv = ActionServer(self, Fibonacci, '/fibonacci', self.on_fib)
        self.act_cli = ActionClient(self, Fibonacci, 'fib_goal')

        self.timer = self.create_timer(1.0 / 20.0, self.timer_callback)

    def on_cmd(self, msg):
        pass

    def on_add(self, req, resp):
        return resp

    def on_fib(self, goal_handle):
        return Fibonacci.Result()

    def timer_callback(self):
        pass


class DynamicNamesNode(Node):
    def __init__(self, prefix: str, dynamic_topic: str):
        super().__init__(f'{prefix}_dyn')
        param_key = 'runtime_key'
        self.declare_parameter(param_key, 7)
        self.pub_var = self.create_publisher(StrMsg, dynamic_topic, 10)
        self.sub_fstr = self.create_subscription(StrMsg, f'/{prefix}/telemetry', self.cb, 10)
        self.pub_concat = self.create_publisher(StrMsg, '/' + prefix + '/out', 10)

    def cb(self, msg):
        pass
